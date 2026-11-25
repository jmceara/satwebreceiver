// SPDX-License-Identifier: GPL-3.0-or-later

//! The hardware campaign runner and its result file, exercised on simulated units (task 045,
//! level 1: no hardware, no native library). The campaign itself, on real units, is
//! `tests/hardware_campaign.rs`.

#![cfg(feature = "driver-simulated")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::time::Duration;

use swr_sdr_hal::simulated::{self, Pacing, Profile, SimulatedUnit};
use swr_sdr_hal::testing::campaign::{CampaignConfig, HostInfo, Outcome, run_campaign};

fn config() -> CampaignConfig {
    let mut config = CampaignConfig::new(HostInfo::detect("test host"));
    config.run = Duration::from_millis(200);
    config.rates = Some(vec![1_000_000, 2_000_000]);
    config.cycles = 2;
    config.bias_tee = true;
    config.library = Some("simulated 1.0".to_owned());
    config
}

fn install(id: &str, profile: Profile) -> simulated::InstalledUnit {
    simulated::install(SimulatedUnit {
        pacing: Pacing::RealTime,
        ..SimulatedUnit::new(id, profile)
    })
    .unwrap()
}

fn step<'a>(
    report: &'a swr_sdr_hal::testing::campaign::CampaignReport,
    name: &str,
) -> &'a swr_sdr_hal::testing::campaign::Step {
    report
        .steps
        .iter()
        .find(|s| s.name == name)
        .unwrap_or_else(|| panic!("no step {name}"))
}

/// A strict JSON reader: the result file must parse, whatever reads it later.
#[allow(clippy::too_many_lines)] // one small recursive-descent reader
fn parse_json(text: &str) -> Result<(), String> {
    struct Reader<'a> {
        bytes: &'a [u8],
        at: usize,
    }
    impl Reader<'_> {
        fn skip(&mut self) {
            while self.bytes.get(self.at).is_some_and(u8::is_ascii_whitespace) {
                self.at += 1;
            }
        }
        fn expect(&mut self, byte: u8) -> Result<(), String> {
            self.skip();
            if self.bytes.get(self.at) == Some(&byte) {
                self.at += 1;
                Ok(())
            } else {
                Err(format!("expected {} at {}", byte as char, self.at))
            }
        }
        fn word(&mut self, word: &str) -> Result<(), String> {
            if self.bytes[self.at..].starts_with(word.as_bytes()) {
                self.at += word.len();
                Ok(())
            } else {
                Err(format!("bad literal at {}", self.at))
            }
        }
        fn string(&mut self) -> Result<(), String> {
            self.expect(b'"')?;
            loop {
                match self.bytes.get(self.at) {
                    None => return Err("unterminated string".into()),
                    Some(b'"') => {
                        self.at += 1;
                        return Ok(());
                    }
                    Some(b'\\') => self.at += 2,
                    Some(c) if *c < 0x20 => return Err("raw control character".into()),
                    Some(_) => self.at += 1,
                }
            }
        }
        fn value(&mut self) -> Result<(), String> {
            self.skip();
            match self.bytes.get(self.at) {
                Some(b'{') => {
                    self.at += 1;
                    self.skip();
                    if self.bytes.get(self.at) == Some(&b'}') {
                        self.at += 1;
                        return Ok(());
                    }
                    loop {
                        self.skip();
                        self.string()?;
                        self.expect(b':')?;
                        self.value()?;
                        self.skip();
                        match self.bytes.get(self.at) {
                            Some(b',') => self.at += 1,
                            Some(b'}') => {
                                self.at += 1;
                                return Ok(());
                            }
                            _ => return Err(format!("bad object at {}", self.at)),
                        }
                    }
                }
                Some(b'[') => {
                    self.at += 1;
                    self.skip();
                    if self.bytes.get(self.at) == Some(&b']') {
                        self.at += 1;
                        return Ok(());
                    }
                    loop {
                        self.value()?;
                        self.skip();
                        match self.bytes.get(self.at) {
                            Some(b',') => self.at += 1,
                            Some(b']') => {
                                self.at += 1;
                                return Ok(());
                            }
                            _ => return Err(format!("bad array at {}", self.at)),
                        }
                    }
                }
                Some(b'"') => self.string(),
                Some(b't') => self.word("true"),
                Some(b'f') => self.word("false"),
                Some(b'n') => self.word("null"),
                Some(c) if c.is_ascii_digit() || *c == b'-' => {
                    while self
                        .bytes
                        .get(self.at)
                        .is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c))
                    {
                        self.at += 1;
                    }
                    Ok(())
                }
                _ => Err(format!("unexpected input at {}", self.at)),
            }
        }
    }
    let mut reader = Reader {
        bytes: text.as_bytes(),
        at: 0,
    };
    reader.value()?;
    reader.skip();
    if reader.at == text.len() {
        Ok(())
    } else {
        Err("trailing text".into())
    }
}

#[test]
fn a_full_unit_runs_every_step_and_the_result_file_is_valid_json() {
    let unit = install("campaign-full", Profile::Full);
    let report = run_campaign(simulated::entry_point(), unit.descriptor(), &config());
    assert!(report.passed(), "{:?}", report.failures());
    assert!(report.simulated);
    assert_eq!(report.serial.as_deref().map(|s| &s[..4]), Some("****"));
    assert!(report.contract.as_ref().unwrap().checks > 50);
    // Two rates in each format the profile has.
    assert_eq!(report.streams.len(), 6, "{:?}", report.streams);
    for run in &report.streams {
        assert!(run.samples > 0, "{run:?}");
        assert!(run.max_gap_ms >= 0.0);
        assert!(run.error.is_none(), "{run:?}");
    }
    assert!(!report.round_trips.is_empty());
    assert!(report.round_trips.iter().all(|t| t.consistent));
    assert_eq!(step(&report, "bias_tee").outcome, Outcome::Passed);
    assert_eq!(step(&report, "connect_cycles").outcome, Outcome::Passed);
    assert_eq!(
        step(&report, "retune_while_streaming").outcome,
        Outcome::Passed
    );
    assert!(matches!(
        step(&report, "unplug_replug").outcome,
        Outcome::NotRun(_)
    ));

    let dir = std::env::temp_dir().join(format!("swr-campaign-test-{}", std::process::id()));
    let path = report.write_json(&dir).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    std::fs::remove_dir_all(&dir).unwrap();
    parse_json(&text).unwrap_or_else(|e| panic!("{e}\n{text}"));
    assert!(text.contains("\"schema\": \"swr-hardware-campaign/1\""));
    assert!(text.contains("\"passed\": true"));
    assert!(text.contains("\"library\": \"simulated 1.0\""));
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    assert!(name.contains("-simulated-"), "{name}");
    assert!(name.ends_with("-test-host.json"), "{name}");
    assert!(report.to_markdown().contains("| cs16 | 1000000 |"));
}

#[test]
fn a_unit_without_bias_t_refuses_it_and_the_campaign_still_passes() {
    let unit = install("campaign-minimal", Profile::Minimal);
    let report = run_campaign(simulated::entry_point(), unit.descriptor(), &config());
    assert!(report.passed(), "{:?}", report.failures());
    assert!(matches!(
        step(&report, "bias_tee").outcome,
        Outcome::NotRun(_)
    ));
    // `cu8` only.
    assert!(report.streams.iter().all(|r| r.format == "cu8"));
}

#[test]
fn the_bias_t_stays_off_unless_the_run_allows_it() {
    let unit = install("campaign-no-bias", Profile::Full);
    let mut config = config();
    config.bias_tee = false;
    config.contract_suite = false;
    let report = run_campaign(simulated::entry_point(), unit.descriptor(), &config);
    assert!(report.contract.is_none());
    assert!(matches!(
        step(&report, "bias_tee").outcome,
        Outcome::NotRun(_)
    ));
}

#[test]
fn a_unit_that_cannot_be_opened_is_a_recorded_failure() {
    let unit = install("campaign-gone", Profile::Full);
    let descriptor = unit.descriptor().clone();
    assert!(simulated::uninstall(&descriptor));
    let mut config = config();
    config.contract_suite = false;
    let report = run_campaign(simulated::entry_point(), &descriptor, &config);
    assert!(!report.passed());
    assert_eq!(report.steps[0].name, "connect");
}
