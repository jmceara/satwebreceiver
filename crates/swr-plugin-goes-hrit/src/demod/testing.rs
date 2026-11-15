// SPDX-License-Identifier: GPL-3.0-or-later

//! A driver that runs the six demodulator stages in chain order the way the engine's execution
//! unit does (each output unit handed to the next stage, then recycled as a spare), for tests and
//! benchmarks that need the stages without a pipeline (feature `test-support`, never in the
//! binary).

use std::sync::Arc;
use std::time::{Duration, Instant};

use swr_core::{Cf32, ComplexUnit, PerformanceProfile, Unit};
use swr_plugin::{BuildContext, BuildError, Outcome, Output, ParameterValue, Stage, resolve};

use super::{DemodStage, Telemetry, factories};
use crate::protocol::HritSignal;

/// Reporting interval of the chain's estimates (short, for short synthetic signals).
pub const INTERVAL: Duration = Duration::from_millis(100);

/// The demodulator stages, chained.
pub struct StageChain {
    stages: Vec<Box<dyn Stage>>,
    outputs: Vec<Output>,
    input: Unit,
    block: usize,
    sequence: u64,
    data_errors: u64,
    telemetry: Arc<Telemetry>,
    times: Vec<Duration>,
}

fn feed(
    stages: &mut [Box<dyn Stage>],
    outputs: &mut [Output],
    times: &mut [Duration],
    unit: &Unit,
    errors: &mut u64,
    sink: &mut dyn FnMut(&[i8]),
) {
    let (Some((stage, stages)), Some((out, outputs)), Some((time, times))) = (
        stages.split_first_mut(),
        outputs.split_first_mut(),
        times.split_first_mut(),
    ) else {
        if let Unit::SoftBits(soft) = unit {
            sink(soft.data());
        }
        return;
    };
    let start = Instant::now();
    if let Outcome::DataError { count } = stage.process(unit, out) {
        *errors += u64::from(count);
    }
    *time += start.elapsed();
    let produced = out.drain().next();
    if let Some(next) = produced {
        feed(stages, outputs, times, &next, errors, sink);
        out.recycle(next);
    }
}

impl StageChain {
    /// The six stages with their default parameters, except `overrides`, for an input of
    /// `input_rate` samples per second on a machine of `profile`. The stages publish their
    /// estimates every [`INTERVAL`].
    ///
    /// # Errors
    ///
    /// The [`BuildError`] of the first stage that cannot be built (an invalid override is reported
    /// with the code `pipeline.invalid_parameter`).
    pub fn new(
        input_rate: f64,
        profile: &PerformanceProfile,
        overrides: &[(DemodStage, &str, ParameterValue)],
    ) -> Result<Self, BuildError> {
        let signal = HritSignal::GOES_R;
        let telemetry = Arc::new(Telemetry::new(INTERVAL));
        let mut rate = input_rate;
        let mut stages = Vec::new();
        for (stage, factory) in DemodStage::ALL.iter().zip(factories(&signal, &telemetry)) {
            let given = overrides
                .iter()
                .filter(|(s, _, _)| s == stage)
                .map(|(_, k, v)| ((*k).to_owned(), v.clone()))
                .collect();
            let parameters =
                resolve(factory.parameters(), &given).map_err(|issues| BuildError {
                    code: "pipeline.invalid_parameter",
                    message: format!("{issues:?}"),
                })?;
            let context = BuildContext {
                profile,
                input_rate: rate,
            };
            stages.push(factory.build(&parameters, &context)?);
            rate = factory.output_rate(&parameters, rate);
        }
        let block = BuildContext {
            profile,
            input_rate,
        }
        .block_samples();
        let outputs = stages
            .iter()
            .map(|s| Output::with_capacity(s.info().max_outputs_per_input.max(1)))
            .collect();
        Ok(Self {
            stages,
            outputs,
            input: Unit::Complex(ComplexUnit::with_bound(block).map_err(|_| BuildError {
                code: "goes_hrit.stage_build_failed",
                message: "block size".to_owned(),
            })?),
            block,
            sequence: 0,
            data_errors: 0,
            telemetry,
            times: vec![Duration::ZERO; DemodStage::ALL.len()],
        })
    }

    /// Feeds `samples` (cut into units of the profile's block size); `sink` receives the soft
    /// symbols as they leave the last stage. `discontinuity` marks the first unit. Allocates
    /// nothing once every stage has its spares.
    pub fn push(&mut self, samples: &[Cf32], discontinuity: bool, sink: &mut dyn FnMut(&[i8])) {
        let mut first = discontinuity;
        for piece in samples.chunks(self.block) {
            if let Unit::Complex(input) = &mut self.input {
                input.clear();
                let _ = input.extend(piece);
                input.header.sequence = self.sequence;
                input.header.discontinuity = first;
            }
            first = false;
            self.sequence += 1;
            feed(
                &mut self.stages,
                &mut self.outputs,
                &mut self.times,
                &self.input,
                &mut self.data_errors,
                sink,
            );
        }
        // The soft-symbols stage gathers short units into large ones: what it holds is written
        // at the end of every push, so a caller sees the symbols of the samples it gave.
        if let (Some(stage), Some(out)) = (self.stages.last_mut(), self.outputs.last_mut()) {
            stage.flush(out);
            let produced = out.drain().next();
            if let Some(Unit::SoftBits(soft)) = produced {
                sink(soft.data());
                out.recycle(Unit::SoftBits(soft));
            }
        }
    }

    /// The stages, in chain order.
    #[must_use]
    pub fn stages(&self) -> &[Box<dyn Stage>] {
        &self.stages
    }

    /// Time spent in each stage's `process` since the last [`Self::reset_times`], in chain order.
    #[must_use]
    pub fn stage_times(&self) -> &[Duration] {
        &self.times
    }

    /// Clears the per-stage times.
    pub fn reset_times(&mut self) {
        self.times.fill(Duration::ZERO);
    }

    /// Data errors reported by any stage.
    #[must_use]
    pub fn data_errors(&self) -> u64 {
        self.data_errors
    }

    /// The estimates the stages publish.
    #[must_use]
    pub fn telemetry(&self) -> &Arc<Telemetry> {
        &self.telemetry
    }
}
