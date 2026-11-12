// SPDX-License-Identifier: GPL-3.0-or-later

//! The panic boundary (task 072): the single place where the engine catches unwinding. Every call
//! into a stage passes through [`contain`], so a defect in a stage becomes a fatal failure of that
//! stage instead of ending its worker thread or the supervisor. Pipeline code itself never
//! panics; this exists only to contain defects in stages. Catching costs nothing when nothing
//! panics (the workspace keeps `panic = "unwind"` for this reason).

use std::panic::{AssertUnwindSafe, catch_unwind};

use swr_plugin::StageError;

/// The engine's error for a stage that panicked. The panic message reaches the log through the
/// process panic hook, never to the API.
pub(crate) const STAGE_PANICKED: StageError = StageError {
    code: "pipeline.stage_panicked",
    message: "the stage stopped on an internal defect",
};

/// Runs `call`; `None` when it panicked. The stage it touched must be treated as failed: the run
/// ends and the stage is reset before it runs again.
pub(crate) fn contain<T>(call: impl FnOnce() -> T) -> Option<T> {
    catch_unwind(AssertUnwindSafe(call)).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[allow(clippy::panic, reason = "the test checks that a panic is contained")]
    fn a_panic_is_contained_and_a_value_passes_through() {
        assert_eq!(contain(|| 7), Some(7));
        let mut touched = false;
        let result: Option<()> = contain(|| {
            touched = true;
            panic!("a defect");
        });
        assert!(result.is_none());
        assert!(touched);
    }
}
