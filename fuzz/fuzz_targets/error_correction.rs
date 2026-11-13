// SPDX-License-Identifier: GPL-3.0-or-later

//! Fuzz target of error correction (`swr_decoder::correction`, `swr_decoder::reed_solomon`,
//! task 080): frames from the air are untrusted. The first byte chooses the case: a frame of the
//! concatenated decoder (a CCSDS-like chain: rate 1/2 K = 7, NRZ-M, randomizer, RS(255,223)
//! interleaved to 4 in the dual basis) built from the data, repeated or cut to any length; or
//! Reed-Solomon codewords of a code whose parameters the next bytes choose. Properties: no panic;
//! a frame of the wrong length is refused; a valid frame passed every codeword; a codeword declared
//! corrected has zero syndromes (decoding it again changes nothing); an uncorrectable codeword is
//! left as received.
//!
//! The same properties run on the stable toolchain in every test run
//! (`crates/swr-decoder/tests/correction.rs`, `noise_is_never_a_valid_frame_and_hostile_input_never_panics`
//! and `hostile_reed_solomon_codewords`).
//!
//! Run, from the repository root's `fuzz/` folder:
//! `cargo +nightly fuzz run error_correction`

#![no_main]

use libfuzzer_sys::fuzz_target;
use swr_decoder::code::ConvolutionalCode;
use swr_decoder::correction::{ConcatenatedDecoder, CorrectionConfig};
use swr_decoder::randomizer::PnSequence;
use swr_decoder::reed_solomon::{GaloisField, InterleavedRs, ReedSolomon, RsParameters};

fn chain() -> Option<ConcatenatedDecoder> {
    let field = GaloisField::new(0x187).ok()?;
    let rs = ReedSolomon::new(&RsParameters {
        field_polynomial: 0x187,
        n: 255,
        k: 223,
        first_root: 112,
        root_spacing: 11,
        dual_basis: Some((0..8).map(|i| field.power(117 * i)).collect()),
    })
    .ok()?;
    ConcatenatedDecoder::new(&CorrectionConfig {
        code: ConvolutionalCode::new(7, &[0x79, 0x5B], &[false, false]).ok()?,
        marker: (0..32).map(|i| ((0x1ACF_FC1Du32 >> (31 - i)) & 1) as u8).collect(),
        differential: true,
        block_octets: 1020,
        randomizer: Some(PnSequence::new(0x1A9, 0xFF, 1020).ok()?),
        reed_solomon: Some(InterleavedRs::new(rs, 4).ok()?),
    })
    .ok()
}

fuzz_target!(|data: &[u8]| {
    let Some((&case, rest)) = data.split_first() else {
        return;
    };
    if case & 1 == 0 {
        let Some(mut decoder) = chain() else { return };
        let len = if case & 2 == 0 { decoder.frame_symbols() } else { rest.len() };
        let frame: Vec<i8> = (0..len)
            .map(|i| rest.get(i % rest.len().max(1)).copied().unwrap_or(0) as i8)
            .collect();
        match decoder.decode(&frame) {
            Ok(r) => {
                assert_eq!(frame.len(), decoder.frame_symbols());
                assert_eq!(r.valid, r.rs_failed == 0);
            }
            Err(_) => assert_ne!(frame.len(), decoder.frame_symbols()),
        }
        return;
    }
    let Some((head, words)) = rest.split_at_checked(4) else {
        return;
    };
    let polynomials = [0x11D, 0x187, 0x12B, 0x13, 0x25];
    let field_polynomial = polynomials[usize::from(head[0]) % polynomials.len()];
    let Ok(field) = GaloisField::new(field_polynomial) else {
        return;
    };
    let order = (1usize << field.bits()) - 1;
    let n = 2 + usize::from(head[1]) % (order - 1);
    let parity = (2 * (1 + usize::from(head[2]) % 8)).min(n - 1 - (n - 1) % 2);
    let Ok(mut code) = ReedSolomon::new(&RsParameters {
        field_polynomial,
        n,
        k: n.saturating_sub(parity),
        first_root: u32::from(head[3]),
        root_spacing: 1 + 2 * u32::from(head[3] % 4),
        dual_basis: None,
    }) else {
        return;
    };
    let mask = order as u8;
    for chunk in words.chunks(n) {
        let mut word: Vec<u8> = chunk.iter().map(|b| b & mask).collect();
        word.resize(n, 0);
        let received = word.clone();
        match code.decode(&mut word) {
            Ok(_) => {
                let again = word.clone();
                assert_eq!(code.decode(&mut word), Ok(0));
                assert_eq!(word, again);
            }
            Err(_) => assert_eq!(word, received),
        }
    }
});
