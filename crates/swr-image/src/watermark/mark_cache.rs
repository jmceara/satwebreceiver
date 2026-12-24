// SPDX-License-Identifier: GPL-3.0-or-later

//! The mark of the last settings, kept (task 397). Building a [`Mark`] reads and decodes the logo, so a
//! server that needs the mark at each request, an animation job and the marking thread share one
//! built from the settings they last saw.

use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use swr_config::Watermark;

use super::{Mark, MarkError};

/// The mark of the last settings. A mark that could not be made (a logo not uploaded yet) is not kept:
/// the next call tries again.
#[derive(Default)]
pub struct MarkCache {
    last: Mutex<Option<(Watermark, String, Arc<Mark>)>>,
}

impl std::fmt::Debug for MarkCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MarkCache").finish_non_exhaustive()
    }
}

impl MarkCache {
    /// The mark `settings` describe for the station called `station`; `logos` is the directory of the
    /// stored logos ([`super::LOGO_DIRECTORY`]).
    ///
    /// # Errors
    ///
    /// [`MarkError`] from [`Mark::new`].
    pub fn get(
        &self,
        settings: &Watermark,
        station: &str,
        logos: &Path,
    ) -> Result<Arc<Mark>, MarkError> {
        let mut last = self.last.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((kept, name, mark)) = last.as_ref()
            && kept == settings
            && name == station
        {
            return Ok(Arc::clone(mark));
        }
        let mark = Arc::new(Mark::new(settings, station, logos)?);
        *last = Some((settings.clone(), station.to_owned(), Arc::clone(&mark)));
        Ok(mark)
    }
}
