// SPDX-License-Identifier: GPL-3.0-or-later

//! Lookup table: every sample is replaced by the entry of a one-dimensional table, a curve from the
//! catalog or one of the `custom` parameter ([`crate::format::LutTable`]). The table is spread over
//! the input range and its values over the output range, so the same table serves 8, 10 and 16 bits
//! and the image keeps the bit depth it was transmitted with. Built once per call as one entry per
//! count (see [`super::lut`]).

use super::lut::{apply_lut, build_lut};
use crate::catalog::{self, CUSTOM, LUT_PRESETS};
use crate::format::{LutTable, MAX_TEXT_BYTES};
use crate::image::Image;
use crate::operation::{Operation, OperationError};
use crate::param::{ParamDescriptor, ParamKind, Params};

/// The lookup table operation.
#[derive(Clone, Copy, Debug, Default)]
pub struct LookupTable;

fn table_of(params: &Params) -> Result<LutTable, OperationError> {
    let preset = params.choice("preset");
    if preset == CUSTOM {
        LutTable::parse(params.text("custom")).map_err(|e| OperationError::InvalidTable(e.reason()))
    } else {
        catalog::lut_named(preset).ok_or(OperationError::InvalidTable("no such table"))
    }
}

impl Operation for LookupTable {
    fn id(&self) -> &'static str {
        "lut"
    }

    fn version(&self) -> u32 {
        1
    }

    fn parameters(&self) -> Vec<ParamDescriptor> {
        vec![
            ParamDescriptor {
                name: "preset",
                kind: ParamKind::Choice {
                    options: LUT_PRESETS,
                    default: "identity",
                },
                unit: "",
            },
            ParamDescriptor {
                name: "custom",
                kind: ParamKind::Text {
                    max_len: MAX_TEXT_BYTES,
                },
                unit: "",
            },
        ]
    }

    fn check(&self, params: &Params) -> Result<(), OperationError> {
        table_of(params).map(|_| ())
    }

    fn apply(&self, mut image: Image, params: &Params) -> Result<Image, OperationError> {
        let table = table_of(params)?;
        let max = image.max_value();
        let lut = build_lut(max, |v| {
            u16::try_from(table.output_for(u32::from(v), u32::from(max), u32::from(max)))
                .unwrap_or(max)
        });
        apply_lut(&mut image, &lut);
        Ok(image)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn run(image: Image, parameters: &serde_json::Value) -> Result<Image, OperationError> {
        let params = Params::resolve(&LookupTable.parameters(), parameters).unwrap();
        LookupTable.check(&params)?;
        LookupTable.apply(image, &params)
    }

    #[test]
    fn the_default_is_the_identity_at_every_depth() {
        for bits in [8_u8, 10, 12, 16] {
            let max = u16::try_from((1_u32 << bits) - 1).unwrap();
            let image = Image::new(4, 1, bits, vec![0, 1, max / 2, max]).unwrap();
            assert_eq!(run(image.clone(), &json!({})).unwrap(), image, "{bits}");
        }
    }

    #[test]
    fn a_custom_table_is_resampled_per_bit_depth() {
        let table = json!({"preset": "custom", "custom": "65535 0"});
        let eight = run(Image::new(3, 1, 8, vec![0, 100, 255]).unwrap(), &table).unwrap();
        assert_eq!(eight.samples(), [255, 155, 0]);
        let ten = run(Image::new(3, 1, 10, vec![0, 400, 1023]).unwrap(), &table).unwrap();
        assert_eq!(ten.samples(), [1023, 623, 0]);
        assert_eq!(ten.bits(), 10);
        // A three-entry table: the middle of the input is the middle entry.
        let peak = json!({"preset": "custom", "custom": "0 65535 0"});
        let out = run(Image::new(3, 1, 8, vec![0, 128, 255]).unwrap(), &peak).unwrap();
        assert!(out.samples()[1] >= 253 && out.samples()[0] == 0 && out.samples()[2] == 0);
    }

    #[test]
    fn the_inverted_curve_matches_the_invert_operation() {
        let image = Image::new(5, 1, 8, vec![0, 1, 100, 254, 255]).unwrap();
        let out = run(image.clone(), &json!({"preset": "inverted"})).unwrap();
        let again = super::super::Invert
            .apply(image, &Params::default())
            .unwrap();
        assert_eq!(out, again);
    }

    #[test]
    fn every_curve_is_monotonic_and_keeps_the_ends_it_names() {
        for preset in &LUT_PRESETS[1..] {
            let max = 1023_u16;
            let image =
                Image::new(u32::from(max) + 1, 1, 10, (0..=max).collect::<Vec<_>>()).unwrap();
            let out = run(image, &json!({"preset": preset})).unwrap();
            let samples = out.samples();
            if *preset == "inverted" {
                assert!(samples.windows(2).all(|w| w[0] >= w[1]), "{preset}");
            } else {
                assert!(samples.windows(2).all(|w| w[0] <= w[1]), "{preset}");
                assert_eq!((samples[0], samples[1023]), (0, 1023), "{preset}");
            }
        }
    }

    #[test]
    fn a_table_that_cannot_be_read_is_refused_when_the_chain_is_checked() {
        for custom in ["", "5", "1 2 x", "0 70000"] {
            let params = Params::resolve(
                &LookupTable.parameters(),
                &json!({"preset": "custom", "custom": custom}),
            )
            .unwrap();
            assert!(
                matches!(
                    LookupTable.check(&params),
                    Err(OperationError::InvalidTable(_))
                ),
                "{custom:?}"
            );
        }
    }
}
