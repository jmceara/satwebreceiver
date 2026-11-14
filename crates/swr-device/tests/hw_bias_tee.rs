// SPDX-License-Identifier: GPL-3.0-or-later

//! Level 2 (real hardware): the Bias-T policy on a real receiver with a controllable Bias-T,
//! for example the Airspy Mini (docs/modules/swr-device.md#bias-t-policy).
//!
//! Run on the machine the receiver is plugged into, with a voltmeter on the antenna connector
//! (or a powered LNA) and **nothing that a Bias-T could damage connected**:
//!
//! ```text
//! SWR_HW_DEVICE=<serial> SWR_HW_HOLD_SECONDS=20 cargo test -p swr-device --test hw_bias_tee -- --ignored hw_ --nocapture
//! ```
//!
//! `SWR_HW_DEVICE` is the serial of the unit when more than one is connected;
//! `SWR_HW_HOLD_SECONDS` is how long the Bias-T stays on for the measurement (default 10). The
//! test prints each step; the voltage read and the equipment are recorded in the Execution log of
//! the task and in the device document of `docs/hardware/`. The test needs the driver of the unit
//! (a build feature `driver-<name>` of `swr-sdr-hal`); with a driver that is `Not Implemented`
//! it fails at the connection.

#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic,
    clippy::print_stdout
)]

use std::thread;
use std::time::Duration;

use swr_core::EventBus;
use swr_device::{
    BiasTeeCapability, BiasTeeReading, ConnectionManager, ConnectionSettings, DeviceManager,
    DiscoverySettings, DriverSource,
};
use swr_sdr_hal::contract::{
    AgcSetting, Decibels, DeviceSettings, GainMode, Hertz, SamplesPerSecond,
};

#[test]
#[ignore = "hardware: airspy mini or another receiver with a controllable bias-t"]
fn hw_bias_tee_is_off_by_default_switches_on_and_off_and_is_released_off() {
    let wanted = std::env::var("SWR_HW_DEVICE").ok();
    let hold = std::env::var("SWR_HW_HOLD_SECONDS")
        .ok()
        .and_then(|s| s.parse::<u64>().ok())
        .unwrap_or(10);
    let devices = DeviceManager::new(
        DriverSource::registry(),
        DiscoverySettings::default(),
        EventBus::new(),
    );
    devices.scan_now();
    let list = devices.list();
    let entry = list
        .devices
        .iter()
        .find(|e| {
            !e.descriptor.simulated
                && wanted
                    .as_deref()
                    .is_none_or(|serial| e.descriptor.serial.as_deref() == Some(serial))
        })
        .expect("no real receiver found: plug it in, or set SWR_HW_DEVICE to its serial");
    let id = entry.id.clone();
    println!("device {id}: {:?}", entry.descriptor);

    let manager = ConnectionManager::new(devices, ConnectionSettings::default(), None);
    manager.connect(&id).unwrap();

    // The capability and its limits come from the driver, from the hardware documents.
    let status = manager.bias_tee(&id).unwrap();
    println!("capability: {:?}", status.capability);
    let BiasTeeCapability::Supported(limits) = status.capability else {
        panic!("this receiver has no controllable Bias-T: nothing to test");
    };
    println!(
        "read-back: {}, voltage {:?} mV, current {:?} mA, limitations {:?}",
        limits.readback, limits.voltage_mv, limits.max_current_ma, limits.limitations
    );

    // Off after connecting: measure 0 V now.
    let caps = manager.capabilities(&id).unwrap();
    let rate = match &caps.sample_rates {
        swr_sdr_hal::contract::ValueSet::List(rates) => rates[0],
        swr_sdr_hal::contract::ValueSet::Ranges(_) => SamplesPerSecond(2_400_000),
    };
    let settings = DeviceSettings {
        frequency: Hertz(137_100_000),
        sample_rate: rate,
        bandwidth: None,
        // A receiver without an overall gain (the Airspy family) takes its first preset; one with
        // an overall gain takes the lowest value it declares (an RTL-SDR accepts only the values
        // of its tuner's table).
        gain: match (&caps.gain.overall, caps.gain.presets.first()) {
            (None, Some(preset)) => GainMode::Preset {
                name: preset.name.clone(),
                index: 0,
            },
            (Some(overall), _) => GainMode::Overall(overall.min().unwrap_or(Decibels(0.0))),
            (None, None) => GainMode::Stages(Vec::new()),
        },
        agc: AgcSetting::Off,
        bias_tee: false,
        format: caps.formats[0].format,
        device_settings: Vec::new(),
    };
    manager.configure(&id, &settings).unwrap();
    println!(
        "after connecting: {:?}",
        manager.bias_tee(&id).unwrap().reading
    );
    assert!(matches!(
        manager.bias_tee(&id).unwrap().reading,
        BiasTeeReading::Known { enabled: false, .. }
    ));

    println!("switching the Bias-T ON for {hold} s: measure the antenna connector now");
    assert!(manager.set_bias_tee(&id, true).unwrap());
    println!("state: {:?}", manager.bias_tee(&id).unwrap().reading);
    thread::sleep(Duration::from_secs(hold));

    println!("switching the Bias-T OFF: the voltage must go to 0 V");
    assert!(!manager.set_bias_tee(&id, false).unwrap());
    println!("state: {:?}", manager.bias_tee(&id).unwrap().reading);
    thread::sleep(Duration::from_secs(hold.min(5)));

    // Released off: switch it on, then shut down; the voltage must be 0 V afterwards.
    manager.set_bias_tee(&id, true).unwrap();
    println!("ON again; the shutdown must switch it off");
    manager.shutdown(Duration::from_secs(5));
    println!("shut down: measure 0 V on the antenna connector");
}
