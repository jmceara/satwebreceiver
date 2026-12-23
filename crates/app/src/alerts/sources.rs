// SPDX-License-Identifier: GPL-3.0-or-later

//! From what the modules publish to observations of the alert sources (task 313): which reading of
//! which source each event is, and the last state of each subject, so that the states can be
//! observed again after a change of the rules or a lost event.

use std::collections::BTreeMap;

use swr_alert::{AlertSource, Observation, Reading, STATION_SUBJECT};
use swr_core::{StandardState, StorageLevel};
use swr_device::Lifecycle;
use swr_pipeline::{State, reasons};

/// Receives each observation.
pub type Out<'a> = dyn FnMut(&Observation<'_>) + 'a;

fn state(out: &mut Out<'_>, source: AlertSource, subject: &str, on: bool) {
    out(&Observation {
        source,
        subject,
        reading: Reading::State(on),
    });
}

/// An event of `source` about `subject`.
pub fn event(out: &mut Out<'_>, source: AlertSource, subject: &str) {
    out(&Observation {
        source,
        subject,
        reading: Reading::Event,
    });
}

/// The last state of each subject. Each map is bounded by what it follows: the volumes of the
/// machine, the devices that are lost and the configured pipelines.
#[derive(Default)]
pub struct States {
    /// Lost devices.
    lost: BTreeMap<String, swr_device::DeviceId>,
    /// Reason code of the state of the station, with whether it is an error.
    station: Option<(String, bool)>,
    /// Pipelines, by instance.
    pipelines: BTreeMap<String, State>,
    /// Volumes that are over a threshold.
    volumes: BTreeMap<String, StorageLevel>,
}

impl States {
    /// The life-cycle state of a device.
    pub fn device(&mut self, id: &swr_device::DeviceId, now: Lifecycle, out: &mut Out<'_>) {
        let lost = matches!(
            now,
            Lifecycle::Reconnecting | Lifecycle::Lost | Lifecycle::Failed
        );
        let subject = id.to_string();
        state(out, AlertSource::DeviceDisconnected, &subject, lost);
        if lost {
            self.lost.insert(subject, id.clone());
        } else {
            self.lost.remove(&subject);
        }
    }

    /// The devices last seen lost.
    pub fn lost_devices(&self) -> Vec<swr_device::DeviceId> {
        self.lost.values().cloned().collect()
    }

    /// The state of the station, whose subject is its reason code.
    pub fn station(&mut self, now: &StandardState, out: &mut Out<'_>) {
        let current = now.reason().map(|reason| {
            let error = matches!(now, StandardState::Error(_));
            (reason.code().to_owned(), error)
        });
        if let Some((code, _)) = &self.station
            && current.as_ref().is_none_or(|(now, _)| now != code)
        {
            state(out, AlertSource::ModuleWarning, code, false);
            state(out, AlertSource::ModuleError, code, false);
        }
        if let Some((code, error)) = &current {
            state(out, AlertSource::ModuleWarning, code, true);
            state(out, AlertSource::ModuleError, code, *error);
        }
        self.station = current;
    }

    /// The state of a pipeline.
    pub fn pipeline(&mut self, name: &str, now: &State, out: &mut Out<'_>) {
        let error = matches!(now, State::Error(_));
        let warning = matches!(now, State::Warning(_));
        let unlocked = matches!(now, State::Warning(why) if why.code() == reasons::LOCK_LOST.0);
        state(out, AlertSource::PipelineWarning, name, warning || error);
        state(out, AlertSource::PipelineError, name, error);
        state(out, AlertSource::PipelineLockLost, name, unlocked);
        self.pipelines.insert(name.to_owned(), now.clone());
    }

    /// The state of every pipeline: one that is no longer there has no state to alert on.
    pub fn all_pipelines(&mut self, now: &[(String, State)], out: &mut Out<'_>) {
        let known: Vec<String> = self.pipelines.keys().cloned().collect();
        for name in known {
            if !now.iter().any(|(current, _)| *current == name) {
                self.pipeline(&name, &State::Stopped, out);
                self.pipelines.remove(&name);
            }
        }
        for (name, current) in now {
            self.pipeline(name, current, out);
        }
    }

    /// The level of a volume.
    pub fn volume(&mut self, name: &str, now: StorageLevel, out: &mut Out<'_>) {
        let low = now != StorageLevel::Normal;
        state(out, AlertSource::StorageLowSpace, name, low);
        let critical = now == StorageLevel::Error;
        state(out, AlertSource::StorageCriticalSpace, name, critical);
        if low {
            self.volumes.insert(name.to_owned(), now);
        } else {
            self.volumes.remove(name);
        }
    }

    /// Observes again the last known level of the volumes, which no snapshot has.
    pub fn repeat_volumes(&mut self, out: &mut Out<'_>) {
        for (name, level) in self.volumes.clone() {
            self.volume(&name, level, out);
        }
    }

    /// While no pipeline processes data nothing can arrive, so the time without products does not
    /// count. Call it at every step of the evaluation.
    pub fn arrivals(&self, out: &mut Out<'_>) {
        let receiving = self
            .pipelines
            .values()
            .any(|state| matches!(state, State::Running | State::Warning(_)));
        if !receiving {
            out(&Observation {
                source: AlertSource::ProductsReceived,
                subject: STATION_SUBJECT,
                reading: Reading::Unavailable,
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use swr_core::StateReason;
    use swr_pipeline::Reason;

    use super::*;

    /// The observations a call made, as `source subject on`.
    fn seen(call: impl FnOnce(&mut Out<'_>)) -> Vec<String> {
        let mut seen = Vec::new();
        call(&mut |o: &Observation<'_>| {
            let reading = match o.reading {
                Reading::State(on) => on.to_string(),
                other => format!("{other:?}"),
            };
            seen.push(format!("{} {} {reading}", o.source.name(), o.subject));
        });
        seen
    }

    #[test]
    fn a_change_of_reason_ends_the_previous_one() {
        let mut states = States::default();
        let warning = |code: &str| StandardState::Warning(StateReason::new(code, "text"));
        assert!(seen(|out| states.station(&StandardState::Running, out)).is_empty());
        assert_eq!(
            seen(|out| states.station(&warning("a"), out)),
            ["module.warning a true", "module.error a false"]
        );
        assert_eq!(
            seen(|out| states.station(&StandardState::Error(StateReason::new("b", "")), out)),
            [
                "module.warning a false",
                "module.error a false",
                "module.warning b true",
                "module.error b true"
            ]
        );
        assert_eq!(
            seen(|out| states.station(&StandardState::Running, out)),
            ["module.warning b false", "module.error b false"]
        );
    }

    #[test]
    fn a_pipeline_without_lock_is_a_warning_of_its_own_and_a_removed_one_ends() {
        let mut states = States::default();
        let (code, key) = reasons::LOCK_LOST;
        let unlocked = State::Warning(Reason::new(code, key));
        assert_eq!(
            seen(|out| states.pipeline("p", &unlocked, out)),
            [
                "pipeline.warning p true",
                "pipeline.error p false",
                "pipeline.lock_lost p true"
            ]
        );
        let failed = State::Error(Reason::new("x.y", "k"));
        assert_eq!(
            seen(|out| states.pipeline("p", &failed, out)),
            [
                "pipeline.warning p true",
                "pipeline.error p true",
                "pipeline.lock_lost p false"
            ]
        );
        assert_eq!(
            seen(|out| states.all_pipelines(&[], out)),
            [
                "pipeline.warning p false",
                "pipeline.error p false",
                "pipeline.lock_lost p false"
            ]
        );
        assert!(seen(|out| states.all_pipelines(&[], out)).is_empty());
    }

    #[test]
    fn the_time_without_products_counts_only_while_a_pipeline_processes() {
        let mut states = States::default();
        let unavailable = ["products.received station Unavailable"];
        assert_eq!(seen(|out| states.arrivals(out)), unavailable);
        let _ = seen(|out| states.pipeline("p", &State::Running, out));
        assert!(seen(|out| states.arrivals(out)).is_empty());
        let _ = seen(|out| states.pipeline("p", &State::Stopped, out));
        assert_eq!(seen(|out| states.arrivals(out)), unavailable);
    }

    #[test]
    fn the_level_of_a_volume_is_observed_again() {
        let mut states = States::default();
        let expected = [
            "storage.low_space /data true",
            "storage.critical_space /data false",
        ];
        assert_eq!(
            seen(|out| states.volume("/data", StorageLevel::Warning, out)),
            expected
        );
        assert_eq!(seen(|out| states.repeat_volumes(out)), expected);
        assert_eq!(
            seen(|out| states.volume("/data", StorageLevel::Normal, out)),
            [
                "storage.low_space /data false",
                "storage.critical_space /data false"
            ]
        );
        assert!(seen(|out| states.repeat_volumes(out)).is_empty());
    }
}
