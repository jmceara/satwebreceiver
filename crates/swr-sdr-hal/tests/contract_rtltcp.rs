// SPDX-License-Identifier: GPL-3.0-or-later

//! The `rtl_tcp` client driver (task 281) against the contract suite: the scriptable test server of
//! task 279 speaks `rtl_tcp` (greeting, then a byte stream) on loopback, for each kind of greeting
//! the driver distinguishes. No network beyond loopback, no dongle.

#![cfg(feature = "driver-rtltcp")]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use swr_sdr_hal::contract::{DeviceSetting, RemoteEndpoint, SettingValue};
use swr_sdr_hal::testing::net_server::{ServerScript, TestServer};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverId, find};

/// The greeting of a server: `RTL0`, tuner type and gain count, big-endian.
fn greeting(tuner: u32, gains: u32) -> Vec<u8> {
    let mut bytes = b"RTL0".to_vec();
    bytes.extend_from_slice(&tuner.to_be_bytes());
    bytes.extend_from_slice(&gains.to_be_bytes());
    bytes
}

fn run(name: &str, tuner: u32, gains: u32, bias_tee_fork: bool) {
    let server = TestServer::start(ServerScript {
        greeting: greeting(tuner, gains),
        // 2 MS/s of 8-bit IQ.
        rate: Some(4_000_000),
        chunk_bytes: 16_384,
        ..ServerScript::default()
    })
    .unwrap();
    let mut endpoint = RemoteEndpoint::new(
        format!("contract-{name}"),
        DriverId::RtlTcp,
        "127.0.0.1",
        server.port(),
    );
    endpoint.connect_timeout = Duration::from_secs(3);
    if bias_tee_fork {
        endpoint.options.push(DeviceSetting {
            key: "rtltcp.biasTeeFork".into(),
            value: SettingValue::Bool(true),
        });
    }
    let entry_point = find("rtltcp").unwrap().entry_point().unwrap();
    assert!(entry_point.is_remote());
    let target = ContractTarget::remote(&format!("rtl_tcp {name}"), entry_point, &endpoint);
    let report = run_contract_suite(&target);
    assert!(report.passed(), "{report}");
    assert!(report.checks > 100, "{report}");
    // The connections of the suite reached the server, and the station closed them.
    assert!(server.accepted() > 5);
    assert!(server.wait_until(Duration::from_secs(10), |s| s.closed_by_client() >= 1));
}

#[test]
fn an_r820t_server_with_its_gain_table_passes_the_contract_suite() {
    run("r820t", 5, 29, false);
}

#[test]
fn an_r820t_server_with_a_declared_bias_tee_passes_the_contract_suite() {
    run("r820t-bias-tee", 5, 29, true);
}

#[test]
fn an_e4000_server_passes_the_contract_suite() {
    run("e4000", 1, 14, false);
}

#[test]
fn a_server_without_a_known_gain_table_passes_with_gain_indices() {
    run("other-tuner", 9, 10, false);
}

#[test]
fn a_server_without_a_tuner_passes_on_the_sampling_inputs() {
    run("no-tuner", 0, 0, false);
}
