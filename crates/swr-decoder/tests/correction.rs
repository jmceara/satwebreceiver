// SPDX-License-Identifier: GPL-3.0-or-later

//! Error correction (task 080) on **synthetic** data generated in the test (fixed seeds): known
//! vectors per decoder (injected errors within the capability → the exact data and the injected
//! count; beyond → reported uncorrectable, never silently wrong), the concatenated decoder through a
//! test-only encoder of the whole chain, a property test (encode–corrupt–decode, statistics equal
//! to the injected counts) and deterministic fuzzing of hostile frames.
//!
//! The code parameters here are those of a CCSDS-like link chosen for the tests (rate 1/2, K = 7,
//! RS(255,223) interleaved to 4); the GOES-R HRIT values and the reference recordings are tested in
//! `swr-plugin-goes-hrit`.

#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    clippy::cast_precision_loss
)]

use proptest::prelude::*;
use swr_decoder::code::{ConvolutionalCode, nrzm_encode};
use swr_decoder::correction::{ConcatenatedDecoder, CorrectionConfig};
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{
    GaloisField, InterleavedRs, ReedSolomon, RsParameters, Uncorrectable,
};
use swr_decoder::viterbi::{Boundary, ViterbiDecoder};

struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }
    fn below(&mut self, n: usize) -> usize {
        (self.next() % n as u64) as usize
    }
    fn bytes(&mut self, n: usize) -> Vec<u8> {
        (0..n).map(|_| (self.next() >> 24) as u8).collect()
    }
}

fn code() -> ConvolutionalCode {
    ConvolutionalCode::new(7, &[0b111_1001, 0b101_1011], &[false, false]).unwrap()
}

fn unpack(octets: &[u8]) -> Vec<u8> {
    (0..octets.len() * 8)
        .map(|i| (octets[i / 8] >> (7 - i % 8)) & 1)
        .collect()
}

fn soft(coded: &[u8], amplitude: i8) -> Vec<i8> {
    coded
        .iter()
        .map(|&b| if b == 1 { -amplitude } else { amplitude })
        .collect()
}

/// `count` distinct positions below `len`, at least `gap` apart.
fn spread(rng: &mut Rng, len: usize, count: usize, gap: usize) -> Vec<usize> {
    let mut chosen: Vec<usize> = Vec::new();
    while chosen.len() < count {
        let p = rng.below(len);
        if chosen.iter().all(|&c| c.abs_diff(p) >= gap) {
            chosen.push(p);
        }
    }
    chosen
}

#[test]
fn viterbi_corrects_sparse_errors_exactly_and_counts_them() {
    let mut rng = Rng(0x9E37_79B9_7F4A_7C15);
    let mut decoder = ViterbiDecoder::new(&code(), 8160).unwrap();
    for errors in [0, 1, 10, 60, 120] {
        let data = rng.bytes(1020);
        let coded = code().encode(&unpack(&data), 0);
        let mut symbols = soft(&coded, 40);
        for p in spread(&mut rng, symbols.len() - 64, errors, 40) {
            symbols[p] = symbols[p].saturating_neg();
        }
        let mut out = vec![0u8; 1020];
        let r = decoder
            .decode(&symbols, Boundary::Known(0), Boundary::Unknown, &mut out)
            .unwrap();
        assert_eq!(out, data, "{errors} errors");
        assert_eq!(r.corrected_symbols as usize, errors);
        assert_eq!(r.bits, 8160);
    }
}

#[test]
fn viterbi_with_unknown_and_known_boundaries() {
    let mut rng = Rng(77);
    let bits = unpack(&rng.bytes(64));
    let start = 0b10_1101;
    let coded = code().encode(&bits, start);
    let end = code().state_after(&bits, start);
    let mut decoder = ViterbiDecoder::new(&code(), 512).unwrap();
    let mut out = vec![0u8; 64];
    for (s, e) in [
        (Boundary::Unknown, Boundary::Unknown),
        (Boundary::Known(start), Boundary::Known(end)),
    ] {
        let r = decoder.decode(&soft(&coded, 20), s, e, &mut out).unwrap();
        assert_eq!(unpack(&out), bits);
        assert_eq!(r.end_state, end);
        assert_eq!(r.corrected_symbols, 0);
    }
}

#[test]
fn viterbi_under_gaussian_noise_does_better_than_hard_decisions() {
    // Es/N0 ≈ 3 dB: hard decisions are wrong about 2.3 % of the time; the decoder output has far
    // fewer bit errors, and its correction count is close to the channel errors.
    let mut rng = Rng(5);
    let data = rng.bytes(1020);
    let coded = code().encode(&unpack(&data), 0);
    let mut channel_errors = 0u32;
    let symbols: Vec<i8> = coded
        .iter()
        .map(|&b| {
            // Sum of uniforms ≈ Gaussian, sigma 1 relative to amplitude 1.41.
            let g: f64 = (0..12)
                .map(|_| (rng.next() >> 11) as f64 / (1u64 << 53) as f64)
                .sum::<f64>()
                - 6.0;
            let x = if b == 1 { -1.41 } else { 1.41 } + g;
            channel_errors += u32::from((x < 0.0) != (b == 1));
            (x * 30.0).round().clamp(-127.0, 127.0) as i8
        })
        .collect();
    let mut decoder = ViterbiDecoder::new(&code(), 8160).unwrap();
    let mut out = vec![0u8; 1020];
    let r = decoder
        .decode(&symbols, Boundary::Known(0), Boundary::Unknown, &mut out)
        .unwrap();
    let bit_errors: u32 = out
        .iter()
        .zip(&data)
        .map(|(a, b)| (a ^ b).count_ones())
        .sum();
    assert!(channel_errors > 200, "{channel_errors}");
    assert!(
        bit_errors * 20 < channel_errors,
        "{bit_errors} of {channel_errors}"
    );
    assert!(
        r.corrected_symbols.abs_diff(channel_errors) * 10 < channel_errors,
        "{} vs {channel_errors}",
        r.corrected_symbols
    );
}

fn rs(dual: Option<i64>) -> ReedSolomon {
    let field = GaloisField::new(0x187).unwrap();
    ReedSolomon::new(&RsParameters {
        field_polynomial: 0x187,
        n: 255,
        k: 223,
        first_root: 112,
        root_spacing: 11,
        dual_basis: dual.map(|e| (0..8).map(|i| field.power(e * i)).collect()),
    })
    .unwrap()
}

#[test]
fn reed_solomon_corrects_up_to_its_capability_and_refuses_beyond() {
    let mut rng = Rng(0xDEAD_BEEF);
    for dual in [None, Some(117)] {
        let mut code = rs(dual);
        assert_eq!(code.capability(), 16);
        for trial in 0..300 {
            let data = rng.bytes(223);
            let mut parity = vec![0u8; 32];
            code.encode(&data, &mut parity).unwrap();
            let mut codeword = [data.clone(), parity].concat();
            let original = codeword.clone();
            let errors = if trial < 200 {
                trial % 17
            } else {
                17 + trial % 24
            };
            for p in spread(&mut rng, 255, errors, 1) {
                codeword[p] ^= 1 + (rng.next() % 255) as u8;
            }
            let received = codeword.clone();
            if let Ok(count) = code.decode(&mut codeword) {
                assert!(errors <= 16, "{errors} errors decoded as {count}");
                assert_eq!(count, errors);
                assert_eq!(codeword, original);
            } else {
                assert!(errors > 16, "{errors} errors refused");
                assert_eq!(codeword, received, "left as received");
            }
        }
    }
}

#[test]
fn a_shortened_code_and_the_refusals() {
    let mut code = ReedSolomon::new(&RsParameters {
        field_polynomial: 0x11D,
        n: 60,
        k: 50,
        first_root: 0,
        root_spacing: 1,
        dual_basis: None,
    })
    .unwrap();
    let data: Vec<u8> = (0..50).collect();
    let mut parity = vec![0u8; 10];
    code.encode(&data, &mut parity).unwrap();
    let mut word = [data.clone(), parity].concat();
    word[3] ^= 0x55;
    word[59] ^= 1;
    assert_eq!(code.decode(&mut word), Ok(2));
    assert_eq!(&word[..50], &data[..]);
    assert_eq!(code.decode(&mut word[..10]), Err(Uncorrectable));

    let base = RsParameters {
        field_polynomial: 0x187,
        n: 255,
        k: 223,
        first_root: 112,
        root_spacing: 11,
        dual_basis: None,
    };
    let refused = |p: RsParameters| ReedSolomon::new(&p).is_err();
    assert!(
        refused(RsParameters {
            field_polynomial: 0x100,
            ..base.clone()
        }),
        "not primitive"
    );
    assert!(
        refused(RsParameters {
            field_polynomial: 0x3,
            ..base.clone()
        }),
        "degree"
    );
    assert!(refused(RsParameters {
        n: 256,
        ..base.clone()
    }));
    assert!(
        refused(RsParameters {
            k: 224,
            ..base.clone()
        }),
        "odd parity"
    );
    assert!(refused(RsParameters {
        k: 255,
        ..base.clone()
    }));
    assert!(
        refused(RsParameters {
            root_spacing: 15,
            ..base.clone()
        }),
        "not coprime"
    );
    assert!(
        refused(RsParameters {
            dual_basis: Some(vec![1; 8]),
            ..base.clone()
        }),
        "not a basis"
    );
    assert!(refused(RsParameters {
        dual_basis: Some(vec![1; 7]),
        ..base.clone()
    }));
    assert!(InterleavedRs::new(rs(None), 0).is_err());
}

#[test]
fn interleaved_codewords_are_decoded_independently() {
    let mut rng = Rng(42);
    let mut block_code = InterleavedRs::new(rs(Some(117)), 4).unwrap();
    assert_eq!(block_code.block_len(), 1020);
    assert_eq!(block_code.data_len(), 892);
    let mut block = rng.bytes(1020);
    block_code.encode(&mut block).unwrap();
    let original = block.clone();
    // Codeword c holds octets c, c+4, …: 16 errors in codeword 0, 5 in 1, none in 2, 17 in 3.
    for (c, errors) in [(0usize, 16usize), (1, 5), (3, 17)] {
        for i in spread(&mut rng, 255, errors, 1) {
            block[c + 4 * i] ^= 0xA5;
        }
    }
    let r = block_code.decode(&mut block).unwrap();
    assert_eq!(r.corrected, 21);
    assert_eq!(r.failed, 1);
    assert!(!r.valid());
    for i in 0..1020 {
        if i % 4 != 3 {
            assert_eq!(block[i], original[i], "octet {i}");
        }
    }
    assert!(block_code.decode(&mut block[..100]).is_err());
}

#[test]
fn the_ccsds_pseudo_random_sequence() {
    // x^8 + x^7 + x^5 + x^3 + 1 from all ones begins FF 48 0E C0 9A.
    let pn = PnSequence::new(0x1A9, 0xFF, 1020).unwrap();
    assert_eq!(&pn.octets()[..5], &[0xFF, 0x48, 0x0E, 0xC0, 0x9A]);
}

const MARKER: u32 = 0x1ACF_FC1D;

fn config() -> CorrectionConfig {
    CorrectionConfig {
        code: code(),
        marker: (0..32).map(|i| ((MARKER >> (31 - i)) & 1) as u8).collect(),
        differential: true,
        block_octets: 1020,
        randomizer: Some(PnSequence::new(0x1A9, 0xFF, 1020).unwrap()),
        reed_solomon: Some(InterleavedRs::new(rs(Some(117)), 4).unwrap()),
    }
}

/// Test-only encoder of the whole chain: RS, octet errors injected at `octet_errors`,
/// randomization, marker, NRZ-M (state 0 before the marker), convolutional code (register
/// `register` before the marker); soft symbols of amplitude 50.
fn encode_frame(data: &[u8], octet_errors: &[usize], register: u32) -> Vec<i8> {
    let mut block = data.to_vec();
    block.resize(1020, 0);
    InterleavedRs::new(rs(Some(117)), 4)
        .unwrap()
        .encode(&mut block)
        .unwrap();
    for &p in octet_errors {
        block[p] ^= 0x3C;
    }
    PnSequence::new(0x1A9, 0xFF, 1020)
        .unwrap()
        .apply(&mut block);
    let mut bits: Vec<u8> = (0..32).map(|i| ((MARKER >> (31 - i)) & 1) as u8).collect();
    bits.extend(unpack(&block));
    soft(&code().encode(&nrzm_encode(&bits, 0), register), 50)
}

#[test]
fn the_concatenated_decoder_recovers_a_frame_and_counts_each_layer() {
    let mut rng = Rng(2026);
    let mut decoder = ConcatenatedDecoder::new(&config()).unwrap();
    assert_eq!(decoder.frame_symbols(), 16_384);
    assert_eq!(decoder.data_octets(), 892);
    let data = rng.bytes(892);
    // 3 octet errors left by the inner code in codeword 2, 30 channel symbol errors.
    let mut frame = encode_frame(&data, &[2, 6, 10], 0b11_0101);
    for p in spread(&mut rng, 16_384 - 64 - 80, 30, 40) {
        frame[64 + p] = frame[64 + p].saturating_neg();
    }
    let r = decoder.decode(&frame).unwrap();
    assert!(r.valid);
    assert_eq!(decoder.data(), &data[..]);
    assert_eq!(r.rs_corrected, 3);
    assert_eq!(r.viterbi_corrected, 30);
    assert_eq!(r.channel_symbols, 16_320);
    assert!((r.error_rate_estimate() - 30.0 / 16_320.0).abs() < 1e-12);

    // Beyond the outer code: 17 octet errors in one codeword → invalid, counted.
    let errors: Vec<usize> = (0..17).map(|i| 1 + 4 * i * 3).collect();
    let r = decoder.decode(&encode_frame(&data, &errors, 0)).unwrap();
    assert!(!r.valid);
    assert_eq!(r.rs_failed, 1);
    let c = decoder.counters();
    assert_eq!(
        (
            c.frames,
            c.frames_valid,
            c.frames_corrected,
            c.frames_uncorrectable,
            c.rs_corrected
        ),
        (2, 1, 1, 1, 3)
    );
    assert_eq!(c.viterbi_corrected, 30);
    assert!(decoder.decode(&frame[1..]).is_err());
    assert_eq!(decoder.counters().frames_refused, 1);
    decoder.reset();
    assert_eq!(decoder.counters().frames, 0);
}

#[test]
fn noise_is_never_a_valid_frame_and_hostile_input_never_panics() {
    let mut rng = Rng(0xF00D);
    let mut decoder = ConcatenatedDecoder::new(&config()).unwrap();
    for trial in 0..60 {
        let len = match trial % 4 {
            0 => 16_384,
            1 => rng.below(40_000),
            2 => 16_383,
            _ => 0,
        };
        let frame: Vec<i8> = (0..len).map(|_| (rng.next() >> 56) as i8).collect();
        match decoder.decode(&frame) {
            Ok(r) => {
                assert_eq!(len, 16_384);
                assert!(!r.valid, "noise passed Reed-Solomon");
            }
            Err(_) => assert_ne!(len, 16_384),
        }
    }
    // Extreme values only.
    for value in [i8::MIN, i8::MAX, 0] {
        let r = decoder.decode(&vec![value; 16_384]).unwrap();
        assert_eq!(r.channel_symbols, 16_320);
    }
}

#[test]
fn concatenated_refusals() {
    let mut c = config();
    c.marker.clear();
    assert!(ConcatenatedDecoder::new(&c).is_err());
    let mut c = config();
    c.block_octets = 1000;
    assert!(
        ConcatenatedDecoder::new(&c).is_err(),
        "RS block length differs"
    );
    let mut c = config();
    c.block_octets = 0;
    c.reed_solomon = None;
    assert!(ConcatenatedDecoder::new(&c).is_err());
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 24, ..ProptestConfig::default() })]

    /// Encode, corrupt within the capability of each layer, decode: the data comes back and the
    /// statistics equal the injected counts.
    #[test]
    fn encode_corrupt_decode_recovers_the_data(
        seed in any::<u64>(),
        symbol_errors in 0usize..80,
        octet_errors in proptest::collection::vec(0usize..16, 4),
        register in 0u32..64,
    ) {
        let mut rng = Rng(seed | 1);
        let data = rng.bytes(892);
        // Up to 15 octet errors per codeword (codeword c holds octets c, c+4, …).
        let mut positions = Vec::new();
        for (c, &count) in octet_errors.iter().enumerate() {
            for i in spread(&mut rng, 255, count, 1) {
                positions.push(c + 4 * i);
            }
        }
        let mut frame = encode_frame(&data, &positions, register);
        // Sparse channel errors (40 symbols apart), away from the last 80 symbols whose path the
        // end of the frame does not terminate.
        for p in spread(&mut rng, 16_384 - 64 - 80, symbol_errors, 40) {
            frame[64 + p] = frame[64 + p].saturating_neg();
        }
        let mut decoder = ConcatenatedDecoder::new(&config()).unwrap();
        let r = decoder.decode(&frame).unwrap();
        prop_assert!(r.valid);
        prop_assert_eq!(decoder.data(), &data[..]);
        prop_assert_eq!(r.viterbi_corrected as usize, symbol_errors);
        prop_assert_eq!(r.rs_corrected as usize, positions.len());
    }
}

#[test]
fn hostile_reed_solomon_codewords() {
    // The properties of the fuzz target `error_correction` on 2 000 random codewords over random
    // codes: no panic; a corrected word decodes again with no change; an uncorrectable one is left
    // as received.
    let mut rng = Rng(0xC0DE);
    let polynomials = [0x11D, 0x187, 0x12B, 0x13, 0x25];
    let mut corrected = 0;
    for trial in 0..2000 {
        let field_polynomial = polynomials[trial % polynomials.len()];
        let order = (1usize << (31 - u32::leading_zeros(field_polynomial))) - 1;
        let n = 2 + rng.below(order - 1);
        let parity = (2 * (1 + rng.below(8))).min(n - 1 - (n - 1) % 2);
        let Ok(mut code) = ReedSolomon::new(&RsParameters {
            field_polynomial,
            n,
            k: n.saturating_sub(parity),
            first_root: rng.below(256) as u32,
            root_spacing: 1 + 2 * rng.below(4) as u32,
            dual_basis: None,
        }) else {
            continue;
        };
        // Mostly codewords with a few errors, sometimes pure noise.
        let mut word = vec![0u8; n];
        if trial % 3 == 0 {
            for s in &mut word {
                *s = (rng.next() as usize & order) as u8;
            }
        } else {
            let k = n - parity;
            let data: Vec<u8> = (0..k)
                .map(|_| (rng.next() as usize & order) as u8)
                .collect();
            let mut p = vec![0u8; parity];
            code.encode(&data, &mut p).unwrap();
            word = [data, p].concat();
            for _ in 0..rng.below(parity) {
                let i = rng.below(n);
                word[i] ^= (1 + rng.below(order)) as u8;
            }
        }
        let received = word.clone();
        match code.decode(&mut word) {
            Ok(_) => {
                corrected += 1;
                let again = word.clone();
                assert_eq!(code.decode(&mut word), Ok(0));
                assert_eq!(word, again);
            }
            Err(Uncorrectable) => assert_eq!(word, received),
        }
    }
    assert!(corrected > 500, "{corrected}");
}
