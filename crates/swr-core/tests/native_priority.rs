// SPDX-License-Identifier: GPL-3.0-or-later

//! The real system's answer to the elevated priority of the acquisition role (task 385): either
//! applied (a privileged or `LimitNICE` service) or refused with the system's reason, and then
//! reported once for the role however many threads ask. Runs against the real operating system, so
//! it holds on a board where the service is unprivileged (the usual case) and where it is not.

use std::time::Duration;

use swr_core::{Applied, ThreadEventKind, ThreadManager, ThreadRole, ThreadSpec};

#[test]
fn the_real_system_applies_or_refuses_the_acquisition_priority_and_reports_one_refusal_per_role() {
    let threads = ThreadManager::new();
    let events = threads.events(64);
    let mut outcomes = Vec::new();
    for n in 0..3 {
        let handle = threads
            .spawn(
                ThreadSpec::new(format!("swr-acq-{n}"), ThreadRole::Acquisition),
                |_| Ok(()),
            )
            .unwrap();
        outcomes.push(
            handle
                .join_timeout(Duration::from_secs(10))
                .unwrap()
                .priority,
        );
    }
    let mut denials = 0;
    while let Some(delivery) = events.try_recv() {
        if matches!(delivery.event.kind, ThreadEventKind::PriorityDenied { .. }) {
            denials += 1;
        }
    }
    let refused = outcomes
        .iter()
        .filter(|o| matches!(o, Applied::Denied(_)))
        .count();
    println!("outcomes: {outcomes:?}; denial events: {denials}");
    // Whatever the system says, every thread ran, and a refusal is one event, not three.
    assert!(outcomes.iter().all(|o| !matches!(o, Applied::NotRequested)));
    assert_eq!(denials, usize::from(refused > 0));
}
