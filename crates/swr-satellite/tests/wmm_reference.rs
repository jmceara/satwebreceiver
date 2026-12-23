// SPDX-License-Identifier: GPL-3.0-or-later

//! The declination of the World Magnetic Model against the test values NOAA/NCEI publishes with
//! the coefficients (`WMM2025_TestValues.txt` of `WMM2025COF.zip`). The files are not part of the
//! repository (docs/compliance/licensing.md): download the archive named in
//! `swr_satellite::WMM_SOURCE_URL`, extract it beside the archive and point `SWR_WMM_DIR` to the
//! folder that holds `WMM2025COF.zip`, `WMM.COF` and `WMM2025_TestValues.txt`, then run
//! `cargo test -p swr-satellite --test wmm_reference -- --ignored ext_`.

use std::path::PathBuf;

use swr_satellite::{WmmModel, extract_cof};

/// The published declinations have two decimals: half a unit of the last digit, and a little more
/// for the rounding of the published value itself.
const TOLERANCE_DEG: f64 = 0.0051;

#[test]
#[ignore = "external-data: wmm2025-cof-and-test-values"]
fn ext_wmm2025_declination_matches_the_published_test_values() {
    let directory = PathBuf::from(
        std::env::var("SWR_WMM_DIR")
            .expect("SWR_WMM_DIR names the folder of the extracted WMM2025COF.zip"),
    );
    let published = std::fs::read_to_string(directory.join("WMM.COF")).expect("WMM.COF");
    // The station takes the file out of the archive it downloads: the same text as the one extracted here.
    let archive = std::fs::read(directory.join("WMM2025COF.zip")).expect("WMM2025COF.zip");
    let extracted = extract_cof(&archive).expect("the archive holds a coefficient file");
    assert_eq!(
        extracted.replace("\r\n", "\n"),
        published.replace("\r\n", "\n")
    );
    let model = WmmModel::parse(&extracted).expect("the coefficient file parses");
    let values =
        std::fs::read_to_string(directory.join("WMM2025_TestValues.txt")).expect("test values");

    let mut checked = 0;
    let mut worst = 0.0_f64;
    for line in values
        .lines()
        .filter(|line| !line.trim_start().starts_with('#') && !line.trim().is_empty())
    {
        let fields: Vec<f64> = line
            .split_whitespace()
            .map(|field| field.parse().expect("a number"))
            .collect();
        let [year, height_km, latitude, longitude, declination, ..] = fields[..] else {
            panic!("a line of at least five fields: {line}");
        };
        let computed = model
            .declination_deg(latitude, longitude, height_km, year)
            .unwrap_or_else(|| panic!("a declination at {line}"));
        let error = (computed - declination).abs();
        worst = worst.max(error);
        assert!(
            error <= TOLERANCE_DEG,
            "year {year}, height {height_km} km, latitude {latitude}, longitude {longitude}: computed {computed:.4}, published {declination:.2}"
        );
        checked += 1;
    }
    println!("{checked} test points, largest difference {worst:.4} degrees");
    assert!(checked >= 10, "the test values file has its points");
}
