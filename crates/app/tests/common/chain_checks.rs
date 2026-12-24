// SPDX-License-Identifier: GPL-3.0-or-later

//! Checks of the signal chain (task 413) on the chain a replayed pass left: every stage that
//! counts its losses balances (`in = out + lost + dropped + pending`), every stage without a
//! counter says so instead of showing zeros, and the counters never go down between two readings.

#![allow(dead_code, clippy::expect_used, clippy::panic)]

use swr_pipeline::{Chain, ChainStage, ChainStageId, ChainState};

/// The stage `id` of `chain`.
pub fn stage(chain: &Chain, id: ChainStageId) -> &ChainStage {
    chain
        .stages
        .iter()
        .find(|s| s.stage == id)
        .unwrap_or_else(|| panic!("{id:?} is not in the chain"))
}

/// Balance of every stage; returns the stages that were checked. `input_samples` is the pipeline's
/// count of samples taken, which the receiver must show exactly.
pub fn assert_balanced(chain: &Chain, input_samples: Option<u64>) -> Vec<ChainStageId> {
    let mut checked = Vec::new();
    for s in &chain.stages {
        match s.state {
            ChainState::NotImplemented => {
                assert!(
                    s.input.is_none()
                        && s.output.is_none()
                        && s.lost.is_none()
                        && s.pending.is_none(),
                    "{:?} has no counter and must show no number",
                    s.stage
                );
            }
            ChainState::Counting => {
                if let (Some(input), Some(output)) = (s.input, s.output) {
                    assert!(output <= input, "{:?}: out {output} > in {input}", s.stage);
                }
                if let Some(balanced) = s.balanced() {
                    assert!(balanced, "{:?} does not balance: {s:?}", s.stage);
                    checked.push(s.stage);
                }
            }
        }
    }
    assert_eq!(
        stage(chain, ChainStageId::Receiver).input,
        input_samples,
        "the receiver shows the samples the pipeline took"
    );
    checked
}

fn numbers(s: &ChainStage) -> [Option<u64>; 4] {
    [s.input, s.output, s.lost_total(), s.pending]
}

/// No number of `later` is smaller than the same number of `earlier` (same run).
pub fn assert_monotonic(earlier: &Chain, later: &Chain) {
    assert_eq!(earlier.run, later.run, "the two readings are of one run");
    for (a, b) in earlier.stages.iter().zip(&later.stages) {
        assert_eq!(a.stage, b.stage);
        for (x, y) in numbers(a).into_iter().zip(numbers(b)) {
            if let (Some(x), Some(y)) = (x, y) {
                assert!(y >= x, "{:?} went down: {x} to {y}", a.stage);
            }
        }
    }
}
