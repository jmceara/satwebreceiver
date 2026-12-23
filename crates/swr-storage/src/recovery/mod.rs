// SPDX-License-Identifier: GPL-3.0-or-later

//! Recovery after an unexpected shutdown (task 158): the run marker and the history of unclean
//! starts, the scan of the temporary files of atomic writes, the operating-state repository and
//! the stored recovery reports. The sequence itself runs in the composition root; the participant
//! contracts are in `swr_core::recovery`. Documentation: `docs/operations/recovery.md`.

mod marker;
mod repository;
mod temp;

pub use marker::{
    Acquired, MARKER_FILE, MAX_UNCLEAN_KEPT, MarkerError, RECOVERY_DIR, RunMarker, UNCLEAN_FILE,
    acquire, record_unclean_start,
};
pub use repository::{
    MAX_NAME_BYTES, MAX_OPEN_REPORTS, MAX_REPORT_BYTES, RecordedState, StoredReport, acknowledge,
    delete_state_blocking, open_reports_blocking, record_state_blocking, report_from_json, report_to_json,
    states_blocking, store_report_blocking,
};
pub use temp::{TemporaryPattern, remove_temporary};
