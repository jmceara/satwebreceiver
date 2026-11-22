// SPDX-License-Identifier: GPL-3.0-or-later

//! The `SpyServer` client driver (task 282) against the contract suite: the loopback stand-in
//! speaks protocol 2.0.1700 with a scripted `DEVICE_INFO` for an RTL-SDR and for an Airspy, in each
//! sample format the source offers. No network beyond loopback, no receiver.

#![cfg(feature = "driver-spyserver")]
#![allow(clippy::unwrap_used, clippy::panic)]

use std::time::Duration;

use swr_sdr_hal::contract::{DeviceSetting, RemoteEndpoint, SettingValue};
use swr_sdr_hal::testing::spyserver_server::{SpyServerHost, SpyServerScript};
use swr_sdr_hal::testing::{ContractTarget, run_contract_suite};
use swr_sdr_hal::{DriverId, find};

fn run(name: &str, script: SpyServerScript, cu8: bool) {
    let host = SpyServerHost::start(script).unwrap();
    let mut endpoint = RemoteEndpoint::new(
        format!("contract-spy-{name}"),
        DriverId::SpyServer,
        "127.0.0.1",
        host.port(),
    );
    endpoint.connect_timeout = Duration::from_secs(3);
    if cu8 {
        endpoint.options.push(DeviceSetting {
            key: "spyserver.format".into(),
            value: SettingValue::Choice("cu8".into()),
        });
    }
    let entry_point = find("spyserver").unwrap().entry_point().unwrap();
    assert!(entry_point.is_remote());
    let target = ContractTarget::remote(&format!("SpyServer {name}"), entry_point, &endpoint);
    let report = run_contract_suite(&target);
    assert!(report.passed(), "{report}");
    assert!(report.checks > 100, "{report}");
    assert!(host.accepted() > 5);
    assert!(host.iq_messages() > 0, "the suite streamed");
}

#[test]
fn an_rtl_sdr_server_passes_the_contract_suite_in_cs16() {
    run("rtlsdr-cs16", SpyServerScript::rtlsdr(), false);
}

#[test]
fn an_rtl_sdr_server_passes_the_contract_suite_in_cu8() {
    run("rtlsdr-cu8", SpyServerScript::rtlsdr(), true);
}

#[test]
fn an_airspy_server_passes_the_contract_suite() {
    run("airspy", SpyServerScript::airspy(), false);
}
