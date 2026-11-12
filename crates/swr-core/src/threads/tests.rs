// SPDX-License-Identifier: GPL-3.0-or-later

//! Tests of the thread manager: creation per role, priority and affinity outcomes (mocked system,
//! success and denial), panic isolation, restart policy, stop, shutdown with a stuck thread and the
//! registry.

#![allow(clippy::unwrap_used, clippy::panic)]

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use super::os::ThreadOs;
use super::*;

/// Scripted system: records requests; refuses those listed.
#[derive(Default)]
struct MockOs {
    deny_priority: bool,
    deny_affinity: bool,
    calls: Arc<Mutex<Vec<String>>>,
}

impl ThreadOs for MockOs {
    fn set_priority(&self, level: PriorityLevel) -> Result<(), String> {
        self.calls
            .lock()
            .unwrap()
            .push(format!("priority {level:?}"));
        if self.deny_priority {
            Err("Operation not permitted (os error 1)".to_owned())
        } else {
            Ok(())
        }
    }

    fn set_affinity(&self, core: usize) -> Result<(), String> {
        self.calls.lock().unwrap().push(format!("core {core}"));
        if self.deny_affinity {
            Err("Invalid argument (os error 22)".to_owned())
        } else {
            Ok(())
        }
    }
}

fn manager(deny_priority: bool, deny_affinity: bool) -> (ThreadManager, Arc<Mutex<Vec<String>>>) {
    let calls = Arc::new(Mutex::new(Vec::new()));
    let os = MockOs {
        deny_priority,
        deny_affinity,
        calls: Arc::clone(&calls),
    };
    (ThreadManager::with_os(Box::new(os)), calls)
}

const WAIT: Duration = Duration::from_secs(10);

fn kinds(events: &Subscription<ThreadEvent>) -> Vec<ThreadEventKind> {
    let mut out = Vec::new();
    while let Some(delivery) = events.try_recv() {
        out.push(delivery.event.kind);
    }
    out
}

#[test]
fn each_role_gets_its_priority_level_and_the_thread_its_name() {
    let (threads, calls) = manager(false, false);
    for role in ThreadRole::ALL {
        let handle = threads
            .spawn(
                ThreadSpec::new(format!("swr-test-{}", role.as_str()), role),
                |_| {
                    assert!(
                        std::thread::current()
                            .name()
                            .unwrap()
                            .starts_with("swr-test-")
                    );
                    Ok(())
                },
            )
            .unwrap();
        let info = handle.join_timeout(WAIT).unwrap();
        assert_eq!(info.state, ThreadState::Finished);
        assert_eq!(info.role, role);
        let expected = if role.priority() == PriorityLevel::Normal {
            Applied::NotRequested
        } else {
            Applied::Applied
        };
        assert_eq!(info.priority, expected, "{role:?}");
        assert_eq!(info.affinity, Applied::NotRequested);
    }
    assert_eq!(
        *calls.lock().unwrap(),
        ["priority Elevated", "priority Lowered"]
    );
    assert_eq!(threads.threads(), Vec::new());
}

#[test]
fn a_denied_priority_is_recorded_reported_once_per_role_and_not_fatal() {
    let (threads, _calls) = manager(true, false);
    let events = threads.events(64);
    let ran = Arc::new(AtomicU32::new(0));
    for n in 0..3 {
        let ran = Arc::clone(&ran);
        let handle = threads
            .spawn(
                ThreadSpec::new(format!("swr-acq-{n}"), ThreadRole::Acquisition),
                move |_| {
                    ran.fetch_add(1, Ordering::SeqCst);
                    Ok(())
                },
            )
            .unwrap();
        let info = handle.join_timeout(WAIT).unwrap();
        assert!(matches!(info.priority, Applied::Denied(ref r) if r.contains("not permitted")));
    }
    assert_eq!(ran.load(Ordering::SeqCst), 3);
    let denials = kinds(&events)
        .into_iter()
        .filter(|k| matches!(k, ThreadEventKind::PriorityDenied { .. }))
        .count();
    assert_eq!(denials, 1);
}

#[test]
fn affinity_is_requested_only_when_set_and_a_refusal_is_recorded() {
    let (threads, calls) = manager(false, true);
    let handle = threads
        .spawn(
            ThreadSpec::new("swr-sig-a", ThreadRole::Dsp).core(3),
            |_| Ok(()),
        )
        .unwrap();
    let info = handle.join_timeout(WAIT).unwrap();
    assert!(matches!(info.affinity, Applied::Denied(_)));
    assert_eq!(*calls.lock().unwrap(), ["core 3"]);
    let (threads, _) = manager(false, false);
    let handle = threads
        .spawn(
            ThreadSpec::new("swr-acq-b", ThreadRole::Acquisition)
                .core(1)
                .stack_size(256 * 1024),
            |_| Ok(()),
        )
        .unwrap();
    let info = handle.join_timeout(WAIT).unwrap();
    assert_eq!(info.affinity, Applied::Applied);
}

#[test]
fn a_panicking_worker_does_not_affect_another_thread_or_the_process() {
    let (threads, _) = manager(false, false);
    let events = threads.events(64);
    let acquisition = threads
        .spawn(
            ThreadSpec::new("swr-acq-0", ThreadRole::Acquisition),
            |stop| {
                while !stop.wait_timeout(Duration::from_millis(1)) {}
                Ok(())
            },
        )
        .unwrap();
    let worker = threads
        .spawn(ThreadSpec::new("swr-sig-0", ThreadRole::Dsp), |_| {
            panic!("stage exploded")
        })
        .unwrap();
    let info = worker.join_timeout(WAIT).unwrap();
    assert_eq!(info.state, ThreadState::Failed);
    assert_eq!(info.last_failure.as_deref(), Some("stage exploded"));
    assert_eq!(acquisition.info().unwrap().state, ThreadState::Running);
    let seen = kinds(&events);
    assert!(seen.contains(&ThreadEventKind::Panicked {
        message: "stage exploded".to_owned()
    }));
    assert!(seen.contains(&ThreadEventKind::GaveUp));
    acquisition.stop();
    assert_eq!(
        acquisition.join_timeout(WAIT).unwrap().state,
        ThreadState::Finished
    );
}

#[test]
fn a_limited_restart_policy_retries_with_backoff_then_gives_up() {
    let (threads, _) = manager(false, false);
    let events = threads.events(64);
    let runs = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&runs);
    let started = Instant::now();
    let handle = threads
        .spawn(
            ThreadSpec::new("swr-dec-0", ThreadRole::Dsp).restart(RestartPolicy::Limited {
                max_restarts: 3,
                initial_backoff: Duration::from_millis(10),
                max_backoff: Duration::from_millis(25),
            }),
            move |_| {
                let n = counter.fetch_add(1, Ordering::SeqCst);
                if n.is_multiple_of(2) {
                    Err(format!("failure {n}"))
                } else {
                    panic!("panic {n}")
                }
            },
        )
        .unwrap();
    let info = handle.join_timeout(WAIT).unwrap();
    assert_eq!(runs.load(Ordering::SeqCst), 4);
    assert_eq!(info.restarts, 3);
    assert_eq!(info.state, ThreadState::Failed);
    // Backoffs 10, 20 and 25 (capped) milliseconds.
    assert!(started.elapsed() >= Duration::from_millis(55));
    let restarts: Vec<_> = kinds(&events)
        .into_iter()
        .filter_map(|k| match k {
            ThreadEventKind::Restarting { attempt, backoff } => Some((attempt, backoff)),
            _ => None,
        })
        .collect();
    assert_eq!(
        restarts,
        vec![
            (1, Duration::from_millis(10)),
            (2, Duration::from_millis(20)),
            (3, Duration::from_millis(25)),
        ]
    );
}

#[test]
fn a_restart_that_succeeds_ends_finished_and_a_stop_cuts_the_backoff() {
    let (threads, _) = manager(false, false);
    let runs = Arc::new(AtomicU32::new(0));
    let counter = Arc::clone(&runs);
    let policy = RestartPolicy::Limited {
        max_restarts: 5,
        initial_backoff: Duration::from_millis(1),
        max_backoff: Duration::from_millis(1),
    };
    let handle = threads
        .spawn(
            ThreadSpec::new("swr-img-0", ThreadRole::LowPriority).restart(policy),
            move |_| {
                if counter.fetch_add(1, Ordering::SeqCst) == 0 {
                    Err("first run fails".to_owned())
                } else {
                    Ok(())
                }
            },
        )
        .unwrap();
    let info = handle.join_timeout(WAIT).unwrap();
    assert_eq!(info.state, ThreadState::Finished);
    assert_eq!(info.restarts, 1);
    assert_eq!(runs.load(Ordering::SeqCst), 2);

    let long = RestartPolicy::Limited {
        max_restarts: 5,
        initial_backoff: Duration::from_secs(60),
        max_backoff: Duration::from_secs(60),
    };
    let handle = threads
        .spawn(
            ThreadSpec::new("swr-img-1", ThreadRole::LowPriority).restart(long),
            |_| Err("always".to_owned()),
        )
        .unwrap();
    let deadline = Instant::now() + WAIT;
    while handle.info().unwrap().state != ThreadState::Restarting {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let stopped_at = Instant::now();
    handle.stop();
    let info = handle.join_timeout(WAIT).unwrap();
    assert_eq!(info.state, ThreadState::Finished);
    // The backoff is 60 s: a stop that waited for it would take that long.
    assert!(stopped_at.elapsed() < Duration::from_secs(30));
}

#[test]
fn shutdown_stops_cooperative_threads_and_reports_a_stuck_one() {
    let (threads, _) = manager(false, false);
    let release = StopToken::new();
    for name in ["swr-acq-0", "swr-sig-0", "swr-storage"] {
        threads
            .spawn(ThreadSpec::new(name, ThreadRole::Service), |stop| {
                while !stop.wait_timeout(Duration::from_millis(5)) {}
                Ok(())
            })
            .unwrap();
    }
    let stuck_release = release.clone();
    threads
        .spawn(
            ThreadSpec::new("swr-stuck", ThreadRole::Service),
            move |_| {
                // Ignores its own stop token.
                let _ = stuck_release.wait_timeout(WAIT);
                Ok(())
            },
        )
        .unwrap();
    assert_eq!(threads.threads().len(), 4);
    let started = Instant::now();
    let report = threads.shutdown(Duration::from_millis(300));
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(300) && took < Duration::from_secs(5));
    assert!(!report.is_clean());
    assert_eq!(report.stragglers, vec![Arc::<str>::from("swr-stuck")]);
    let mut stopped: Vec<_> = report.stopped.iter().map(ToString::to_string).collect();
    stopped.sort();
    assert_eq!(stopped, ["swr-acq-0", "swr-sig-0", "swr-storage"]);
    assert_eq!(threads.threads(), Vec::new());
    assert!(matches!(
        threads.spawn(ThreadSpec::new("swr-late", ThreadRole::Service), |_| Ok(())),
        Err(SpawnError::ShuttingDown)
    ));
    release.stop();
}

#[test]
fn the_registry_lists_running_threads_and_reap_joins_ended_ones() {
    let (threads, _) = manager(false, false);
    let gate = StopToken::new();
    let gate_of_thread = gate.clone();
    let running = threads
        .spawn(
            ThreadSpec::new("swr-dev-1", ThreadRole::Service),
            move |_| {
                let _ = gate_of_thread.wait_timeout(WAIT);
                Ok(())
            },
        )
        .unwrap();
    let ended = threads
        .spawn(
            ThreadSpec::new("swr-dev-2", ThreadRole::Service),
            |_| Ok(()),
        )
        .unwrap();
    let deadline = Instant::now() + WAIT;
    while ended.info().unwrap().state != ThreadState::Finished {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    let listed = threads.threads();
    assert_eq!(listed.len(), 2);
    assert_eq!(&*listed[0].name, "swr-dev-1");
    assert_eq!(listed[0].state, ThreadState::Running);
    assert!(listed[0].id < listed[1].id);
    let deadline = Instant::now() + WAIT;
    while threads.reap() == 0 {
        assert!(Instant::now() < deadline);
        std::thread::sleep(Duration::from_millis(1));
    }
    assert_eq!(threads.threads().len(), 1);
    assert_eq!(ended.info(), None);
    gate.stop();
    assert!(running.join_timeout(WAIT).is_some());
    assert!(threads.shutdown(Duration::from_secs(1)).is_clean());
}

#[test]
fn the_real_system_never_makes_a_thread_fail() {
    let threads = ThreadManager::new();
    let mut handles = Vec::new();
    for role in ThreadRole::ALL {
        handles.push(
            threads
                .spawn(
                    ThreadSpec::new(format!("swr-os-{}", role.as_str()), role).core(0),
                    |_| Ok(()),
                )
                .unwrap(),
        );
    }
    for handle in handles {
        let info = handle.join_timeout(WAIT).unwrap();
        assert_eq!(info.state, ThreadState::Finished);
        if info.role == ThreadRole::LowPriority && cfg!(any(target_os = "linux", windows)) {
            assert_eq!(info.priority, Applied::Applied);
        }
    }
}

#[test]
fn backoff_doubles_and_is_capped() {
    let policy = RestartPolicy::Limited {
        max_restarts: 40,
        initial_backoff: Duration::from_millis(100),
        max_backoff: Duration::from_secs(5),
    };
    assert_eq!(policy.backoff(0), Some(Duration::from_millis(100)));
    assert_eq!(policy.backoff(1), Some(Duration::from_millis(200)));
    assert_eq!(policy.backoff(39), Some(Duration::from_secs(5)));
    assert_eq!(policy.backoff(40), None);
    assert_eq!(RestartPolicy::Never.backoff(0), None);
}
