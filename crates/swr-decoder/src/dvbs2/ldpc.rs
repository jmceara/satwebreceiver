// SPDX-License-Identifier: GPL-3.0-or-later

//! The LDPC code (EN 302 307-1 clause 5.3.2) and its decoder: normalized min-sum by layers.
//!
//! The standard defines the parity checks by accumulating each information bit `360 g + l` at the
//! addresses `(x + l q) mod 25 920` for every `x` of row `g`, and chaining the parity bits. Check
//! `j` is written here as layer `j mod q`, lane `j / q`: the checks of a layer then use every group
//! of 360 bits through a rotation, so 360 checks are computed at once on plain arrays the compiler
//! vectorizes. The parity bits are kept in the same order (group `j mod q`, lane `j / q`); each
//! check has its own parity bit and the one before it, which for layer 0 is the last group one
//! lane earlier, and nothing for the very first check.

use super::table::{ROWS_OF_3, ROWS_OF_12};
use super::{CODED_BITS, LDPC_DATA_BITS};

/// Checks of a layer, and bits of a group.
const LANES: usize = 360;
/// Layers: `q` of table 7a for rate 3/5.
const LAYERS: usize = 72;
/// Groups of information bits.
const DATA_GROUPS: usize = LDPC_DATA_BITS / LANES;
const GROUPS: usize = CODED_BITS / LANES;
/// Bits of every check: nine information bits and two parity bits.
const DEGREE: usize = 11;
/// Largest magnitude of a message.
const LARGEST: i16 = 127;
/// Stands for a bit that is known to be zero.
const CERTAIN: i16 = 16_000;

type Lane = [i16; LANES];

/// Where a layer reads one of its bits: lane `t` uses bit `t - shift` of the group.
#[derive(Clone, Copy, Debug, Default)]
struct Edge {
    group: usize,
    shift: usize,
}

#[derive(Clone, Debug)]
pub(super) struct Ldpc {
    layers: Vec<[Edge; DEGREE]>,
    /// Current value of every bit, by group.
    values: Vec<Lane>,
    /// Last message of every check to each of its bits.
    messages: Vec<[[i8; LANES]; DEGREE]>,
    max_iterations: u32,
}

/// The rows of the table, one per group of information bits.
fn rows() -> impl Iterator<Item = &'static [u16]> {
    ROWS_OF_12
        .iter()
        .map(|r| &r[..])
        .chain(ROWS_OF_3.iter().map(|r| &r[..]))
}

fn read(values: &Lane, shift: usize, output: &mut Lane) {
    output[shift..].copy_from_slice(&values[..LANES - shift]);
    output[..shift].copy_from_slice(&values[LANES - shift..]);
}

fn add(values: &mut Lane, shift: usize, change: &Lane) {
    let (start, end) = change.split_at(shift);
    for (value, change) in values[..LANES - shift].iter_mut().zip(end) {
        *value += change;
    }
    for (value, change) in values[LANES - shift..].iter_mut().zip(start) {
        *value += change;
    }
}

fn xor(sum: &mut Lane, values: &Lane) {
    for (sum, value) in sum.iter_mut().zip(values) {
        *sum ^= value;
    }
}

fn none_negative(values: &Lane) -> bool {
    values.iter().fold(0, |all, value| all | value) >= 0
}

/// What the checks of a layer say: the product of the signs and the two least magnitudes.
struct Checks {
    sign: Lane,
    least: Lane,
    second: Lane,
}

impl Checks {
    /// Takes one bit of every check: its value without the last message of the check, which is
    /// left in `input`.
    fn gather(&mut self, input: &mut Lane, message: &[i8; LANES]) {
        for t in 0..LANES {
            let value = input[t] - i16::from(message[t]);
            input[t] = value;
            let magnitude = value.max(-value);
            self.sign[t] ^= value;
            self.second[t] = self.second[t].min(self.least[t].max(magnitude));
            self.least[t] = self.least[t].min(magnitude);
        }
    }

    /// The new message to one bit of every check, from the other bits: three quarters of the least
    /// magnitude, the usual correction of the min-sum approximation. `change` is the difference
    /// from the last message.
    #[allow(clippy::cast_possible_truncation)] // A message is at most 95.
    fn answer(&self, input: &Lane, message: &mut [i8; LANES], change: &mut Lane) {
        for t in 0..LANES {
            let value = input[t];
            // All ones where this bit has the least magnitude.
            let own = -i16::from(value.max(-value) <= self.least[t]);
            let least = (self.second[t] & own) | (self.least[t] & !own);
            let negative = (self.sign[t] ^ value) >> 15;
            let new = (((least * 3) >> 2) ^ negative) - negative;
            change[t] = new - i16::from(message[t]);
            message[t] = new as i8;
        }
    }
}

impl Ldpc {
    pub(super) fn new(max_iterations: u32) -> Self {
        let mut layers = vec![[Edge::default(); DEGREE]; LAYERS];
        let mut filled = [0; LAYERS];
        for (group, row) in rows().enumerate() {
            for &address in row {
                let address = usize::from(address);
                let layer = address % LAYERS;
                layers[layer][filled[layer]] = Edge {
                    group,
                    shift: address / LAYERS,
                };
                filled[layer] += 1;
            }
        }
        for (layer, edges) in layers.iter_mut().enumerate() {
            edges[DEGREE - 2] = Edge {
                group: DATA_GROUPS + layer,
                shift: 0,
            };
            edges[DEGREE - 1] = if layer == 0 {
                Edge {
                    group: GROUPS - 1,
                    shift: 1,
                }
            } else {
                Edge {
                    group: DATA_GROUPS + layer - 1,
                    shift: 0,
                }
            };
        }
        Self {
            layers,
            values: vec![[0; LANES]; GROUPS],
            messages: vec![[[0; LANES]; DEGREE]; LAYERS],
            max_iterations,
        }
    }

    /// Position in the frame of the bit of a group and lane.
    fn position(group: usize, lane: usize) -> usize {
        match group.checked_sub(DATA_GROUPS) {
            None => group * LANES + lane,
            Some(layer) => LDPC_DATA_BITS + lane * LAYERS + layer,
        }
    }

    /// Decodes a frame; returns the iterations and whether the result is a codeword.
    pub(super) fn decode(&mut self, soft: &[i8; CODED_BITS]) -> (u32, bool) {
        for (group, values) in self.values.iter_mut().enumerate() {
            for (lane, value) in values.iter_mut().enumerate() {
                *value = i16::from(soft[Self::position(group, lane)]);
            }
        }
        self.messages.fill([[0; LANES]; DEGREE]);
        for iteration in 1..=self.max_iterations {
            let mut satisfied = true;
            for layer in 0..LAYERS {
                satisfied &= self.update(layer);
            }
            if (satisfied || iteration == self.max_iterations) && self.is_codeword() {
                return (iteration, true);
            }
        }
        (self.max_iterations, false)
    }

    /// One layer. Returns whether its checks were satisfied before it.
    fn update(&mut self, layer: usize) -> bool {
        let edges = &self.layers[layer];
        let messages = &mut self.messages[layer];
        let mut inputs = [[0; LANES]; DEGREE];
        let mut parity = [0; LANES];
        let mut checks = Checks {
            sign: [0; LANES],
            least: [LARGEST; LANES],
            second: [LARGEST; LANES],
        };
        for (i, edge) in edges.iter().enumerate() {
            let input = &mut inputs[i];
            read(&self.values[edge.group], edge.shift, input);
            if layer == 0 && i == DEGREE - 1 {
                input[0] = CERTAIN;
            }
            xor(&mut parity, input);
            checks.gather(input, &messages[i]);
        }
        let mut change = [0; LANES];
        for (i, edge) in edges.iter().enumerate() {
            checks.answer(&inputs[i], &mut messages[i], &mut change);
            if layer == 0 && i == DEGREE - 1 {
                (change[0], messages[i][0]) = (0, 0);
            }
            add(&mut self.values[edge.group], edge.shift, &change);
        }
        none_negative(&parity)
    }

    /// Whether the signs of the values satisfy every check.
    fn is_codeword(&self) -> bool {
        let mut bits = [0_i16; LANES];
        self.layers.iter().enumerate().all(|(layer, edges)| {
            let mut parity = [0_i16; LANES];
            for (i, edge) in edges.iter().enumerate() {
                read(&self.values[edge.group], edge.shift, &mut bits);
                if layer == 0 && i == DEGREE - 1 {
                    bits[0] = 0;
                }
                xor(&mut parity, &bits);
            }
            none_negative(&parity)
        })
    }

    /// Bits whose sign the decoder changed.
    pub(super) fn changed_bits(&self, soft: &[i8; CODED_BITS]) -> u32 {
        self.values
            .iter()
            .enumerate()
            .map(|(group, values)| {
                values
                    .iter()
                    .enumerate()
                    .map(|(lane, &value)| {
                        u32::from((value < 0) != (soft[Self::position(group, lane)] < 0))
                    })
                    .sum::<u32>()
            })
            .sum()
    }

    /// Writes the information bits, most significant first.
    pub(super) fn data(&self, output: &mut [u8]) {
        for (values, octets) in self.values.iter().zip(output.chunks_mut(LANES / 8)) {
            for (values, octet) in values.as_chunks::<8>().0.iter().zip(octets) {
                *octet = values.iter().fold(0, |o, &v| o << 1 | u8::from(v < 0));
            }
        }
    }
}
