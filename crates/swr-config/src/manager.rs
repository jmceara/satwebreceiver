// SPDX-License-Identifier: GPL-3.0-or-later

//! The configuration manager: the current document as an immutable shared snapshot, its revision
//! token, the change notification and the pending-restart indication.
//!
//! Readers take the current [`Snapshot`] (an `Arc`) and work on it without holding any lock; the
//! lock is held only to clone or replace the pointer. Acquisition and DSP threads read their
//! values once, when a stream or pipeline starts, never per block
//! (`docs/architecture/threading.md`).
//!
//! With a [`ConfigStore`] attached ([`ConfigManager::with_store`]), every applied document is
//! first written to the file atomically; the snapshot is replaced only after the file is durable.
//! Writers are serialized by a separate lock, so readers never wait for the disk.

use std::fmt;
use std::str::FromStr;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{SystemTime, UNIX_EPOCH};

use serde_json::Value;
use swr_core::{ConfigurationChanged, EventBus};

use crate::descriptor;
use crate::error::ConfigError;
use crate::persistence::ConfigStore;
use crate::schema::{Section, Settings};
use crate::validation::{ValidationIssue, ValidationReport, Validator};

/// Token that changes on every applied document. An editor sends back the token of the copy it
/// read; a different current token means the copy is stale.
///
/// It is made of a value chosen when the manager starts (so that a token from before a restart
/// never matches) and a sequence number. Its text form is `<start>-<sequence>`, `<start>` in
/// hexadecimal.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Revision {
    start: u64,
    sequence: u64,
}

impl Revision {
    /// The revision following this one.
    fn next(self) -> Self {
        Self {
            start: self.start,
            sequence: self.sequence.wrapping_add(1),
        }
    }

    /// Sequence number, 1 for the document loaded at startup.
    #[must_use]
    pub fn sequence(self) -> u64 {
        self.sequence
    }
}

impl fmt::Display for Revision {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{:016x}-{}", self.start, self.sequence)
    }
}

/// The text is not a revision token.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RevisionParseError;

impl fmt::Display for RevisionParseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("not a configuration revision token")
    }
}

impl std::error::Error for RevisionParseError {}

impl FromStr for Revision {
    type Err = RevisionParseError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let (start, sequence) = text.split_once('-').ok_or(RevisionParseError)?;
        if start.len() != 16 || sequence.is_empty() || !sequence.bytes().all(|b| b.is_ascii_digit())
        {
            return Err(RevisionParseError);
        }
        Ok(Self {
            start: u64::from_str_radix(start, 16).map_err(|_| RevisionParseError)?,
            sequence: sequence.parse().map_err(|_| RevisionParseError)?,
        })
    }
}

/// An applied document with its revision. Immutable; shared through `Arc`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Snapshot {
    revision: Revision,
    settings: Settings,
}

impl Snapshot {
    /// Revision token of this document.
    #[must_use]
    pub fn revision(&self) -> Revision {
        self.revision
    }

    /// The stored document. For an option marked `restart_required`, the value in effect is the
    /// one of [`ConfigManager::startup`] until the process restarts.
    #[must_use]
    pub fn settings(&self) -> &Settings {
        &self.settings
    }
}

/// Result of [`ConfigManager::apply`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Applied {
    /// The document equals the current one: nothing changed and nothing was published.
    Unchanged(Revision),
    /// The document replaced the current one.
    Changed {
        /// New revision.
        revision: Revision,
        /// Sections whose content changed, in schema order.
        sections: Vec<Section>,
        /// Warnings of the validation; they did not block the document.
        warnings: Vec<ValidationIssue>,
    },
}

/// Owner of the current configuration document in memory.
#[derive(Debug)]
pub struct ConfigManager {
    current: Mutex<Arc<Snapshot>>,
    startup: Arc<Settings>,
    events: EventBus<ConfigurationChanged>,
    validator: Validator,
    store: Option<ConfigStore>,
    /// Held by every writer from the revision check to the replacement of the snapshot.
    write: Mutex<()>,
}

impl ConfigManager {
    /// A manager whose current and startup document is `settings`, publishing changes on
    /// `events`.
    #[must_use]
    pub fn new(settings: Settings, events: EventBus<ConfigurationChanged>) -> Self {
        Self::with_validator(settings, events, Validator::default())
    }

    /// Like [`ConfigManager::new`], with the validation gate built by the composition root
    /// (environment context and the validators registered for sections of higher layers).
    /// `settings`, the document at startup, is expected to have been validated by it.
    #[must_use]
    pub fn with_validator(
        settings: Settings,
        events: EventBus<ConfigurationChanged>,
        validator: Validator,
    ) -> Self {
        Self::with_start(start_value(), settings, events, validator, None)
    }

    /// Like [`ConfigManager::with_validator`], with the file store opened at startup
    /// ([`crate::open`]): every applied document is then written to the file before it replaces
    /// the snapshot, and [`ConfigManager::reload`] reads the file again.
    #[must_use]
    pub fn with_store(
        settings: Settings,
        events: EventBus<ConfigurationChanged>,
        validator: Validator,
        store: ConfigStore,
    ) -> Self {
        Self::with_start(start_value(), settings, events, validator, Some(store))
    }

    fn with_start(
        start: u64,
        settings: Settings,
        events: EventBus<ConfigurationChanged>,
        validator: Validator,
        store: Option<ConfigStore>,
    ) -> Self {
        let snapshot = Snapshot {
            revision: Revision { start, sequence: 1 },
            settings: settings.clone(),
        };
        Self {
            current: Mutex::new(Arc::new(snapshot)),
            startup: Arc::new(settings),
            events,
            validator,
            store,
            write: Mutex::new(()),
        }
    }

    /// The file store, when one is attached: recovery records and their acknowledgement.
    #[must_use]
    pub fn store(&self) -> Option<&ConfigStore> {
        self.store.as_ref()
    }

    /// Dry run: the issues of a candidate document, applying nothing.
    #[must_use]
    pub fn dry_run(&self, document: &Value) -> ValidationReport {
        self.validator.dry_run(document)
    }

    /// The typed document of a candidate that passes validation, applying nothing; `None` when it
    /// has an error (a check before a save, task 280, then leaves the refusal to the validation).
    #[must_use]
    pub fn candidate_settings(&self, document: &Value) -> Option<Settings> {
        self.validator
            .validate(document)
            .ok()
            .map(|valid| valid.settings)
    }

    /// Validates a candidate document completely and, only when it has no error, applies it
    /// like [`ConfigManager::apply`]. Nothing of a rejected document takes effect.
    ///
    /// # Errors
    /// [`ConfigError::Validation`] with every issue found, [`ConfigError::StaleRevision`], or the
    /// errors of the write described in [`ConfigManager::apply`].
    pub fn apply_document(
        &self,
        expected: Revision,
        document: &Value,
    ) -> Result<Applied, ConfigError> {
        let valid = self
            .validator
            .validate(document)
            .map_err(ConfigError::Validation)?;
        self.replace(Some(expected), valid.settings, valid.warnings, true)
    }

    /// The current document. Never blocks on a reader; cheap to call.
    #[must_use]
    pub fn snapshot(&self) -> Arc<Snapshot> {
        Arc::clone(&self.current.lock().unwrap_or_else(PoisonError::into_inner))
    }

    /// The document read at startup: the effective value of every `restart_required` option.
    #[must_use]
    pub fn startup(&self) -> &Arc<Settings> {
        &self.startup
    }

    /// The bus on which changes are published.
    #[must_use]
    pub fn events(&self) -> &EventBus<ConfigurationChanged> {
        &self.events
    }

    /// Keys of the `restart_required` options whose stored value differs from the value in
    /// effect since startup, in schema order. Empty when no restart is pending.
    #[must_use]
    pub fn restart_pending(&self) -> Vec<&'static str> {
        descriptor::restart_keys(&self.startup, self.snapshot().settings())
    }

    /// Replaces the current document with `settings` when `expected` is the current revision.
    /// An identical document changes nothing and publishes nothing; a different one gets a new
    /// revision and one [`ConfigurationChanged`] event listing the changed sections.
    ///
    /// The document is validated first, with the same rules as a document read from the file.
    /// With a store attached it is then written to the file atomically (the file in use becomes
    /// the previous good copy) and the snapshot is replaced only once the file is durable. The
    /// document is written as given: overrides of the environment and the command line, applied
    /// at startup, are written only when they are part of it.
    ///
    /// # Errors
    /// Returns [`ConfigError::Validation`] when the document breaks a rule (nothing changes),
    /// [`ConfigError::StaleRevision`] when `expected` is not the current revision,
    /// [`ConfigError::ExternalChange`] when the file was changed outside the application since it
    /// was loaded or written (reload it first), or [`ConfigError::Write`] when the write failed
    /// (the snapshot is unchanged and the file is a complete document).
    #[allow(clippy::needless_pass_by_value)] // the caller hands over the document it built
    pub fn apply(&self, expected: Revision, settings: Settings) -> Result<Applied, ConfigError> {
        let valid = self.validator.validate_settings(&settings)?;
        self.replace(Some(expected), valid.settings, valid.warnings, true)
    }

    /// Reads the file again and, when it passes the validation gate, applies it (new revision,
    /// change event); used after a change made outside the application. An invalid file is
    /// rejected and nothing changes. Without a store there is nothing to read and the current
    /// revision is returned.
    ///
    /// # Errors
    /// The reading and validation errors of the file ([`ConfigError::Read`],
    /// [`ConfigError::Malformed`], [`ConfigError::Validation`] and the others of loading).
    pub fn reload(&self) -> Result<Applied, ConfigError> {
        let Some(store) = &self.store else {
            return Ok(Applied::Unchanged(self.snapshot().revision()));
        };
        let _writer = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        let (settings, warnings) = store.read_for_reload(&self.validator)?;
        self.replace_locked(None, settings, warnings, false)
    }

    /// Replaces the snapshot with a document that already passed validation, writing it first
    /// when `persist` and a store is attached. `expected` `None` skips the revision check.
    fn replace(
        &self,
        expected: Option<Revision>,
        settings: Settings,
        warnings: Vec<ValidationIssue>,
        persist: bool,
    ) -> Result<Applied, ConfigError> {
        let _writer = self.write.lock().unwrap_or_else(PoisonError::into_inner);
        self.replace_locked(expected, settings, warnings, persist)
    }

    /// [`ConfigManager::replace`] with the writer lock held by the caller.
    fn replace_locked(
        &self,
        expected: Option<Revision>,
        settings: Settings,
        warnings: Vec<ValidationIssue>,
        persist: bool,
    ) -> Result<Applied, ConfigError> {
        let current = self.snapshot();
        if let Some(expected) = expected
            && current.revision != expected
        {
            return Err(ConfigError::StaleRevision {
                expected: expected.to_string(),
                current: current.revision.to_string(),
            });
        }
        let sections = current.settings.changed_sections(&settings);
        if sections.is_empty() {
            return Ok(Applied::Unchanged(current.revision));
        }
        if persist && let Some(store) = &self.store {
            store.save(&settings)?;
        }
        let revision = current.revision.next();
        let restart_pending = !descriptor::restart_keys(&self.startup, &settings).is_empty();
        // Only writers change the pointer, and they hold the writer lock.
        *self.current.lock().unwrap_or_else(PoisonError::into_inner) =
            Arc::new(Snapshot { revision, settings });
        let keys: Vec<&'static str> = sections.iter().map(|s| s.key()).collect();
        self.events.publish(ConfigurationChanged::new(
            revision.to_string(),
            keys,
            restart_pending,
        ));
        Ok(Applied::Changed {
            revision,
            sections,
            warnings,
        })
    }
}

/// A value that differs between two runs of the process: the start time mixed with the process
/// identifier.
fn start_value() -> u64 {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    // Truncation keeps the fast-changing low bits, which is what matters here.
    #[allow(clippy::cast_possible_truncation)]
    let low = nanos as u64;
    low ^ (u64::from(std::process::id()) << 32)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::schema::LogLevel;

    fn manager() -> (ConfigManager, swr_core::Subscription<ConfigurationChanged>) {
        let bus = EventBus::new();
        let subscription = bus.subscribe(8);
        (
            ConfigManager::with_start(0xabc, Settings::default(), bus, Validator::default(), None),
            subscription,
        )
    }

    #[test]
    fn a_changed_document_gets_a_new_revision_and_one_event() {
        let (manager, events) = manager();
        let first = manager.snapshot();
        assert_eq!(first.revision().to_string(), "0000000000000abc-1");
        let mut next = Settings::default();
        next.network.port = 9000;
        next.general.log_level = LogLevel::Debug;
        let applied = manager.apply(first.revision(), next.clone()).unwrap();
        let Applied::Changed {
            revision, sections, ..
        } = applied
        else {
            panic!("expected a change");
        };
        assert_eq!(sections, [Section::General, Section::Network]);
        assert_ne!(revision, first.revision());
        assert_eq!(revision.sequence(), 2);
        // The earlier snapshot is untouched; the new one is current.
        assert_eq!(first.settings(), &Settings::default());
        assert_eq!(manager.snapshot().settings(), &next);
        let delivery = events.try_recv().unwrap();
        assert_eq!(delivery.event.revision(), revision.to_string());
        assert_eq!(delivery.event.sections(), ["general", "network"]);
        assert!(delivery.event.restart_pending());
        assert!(events.try_recv().is_none());
    }

    #[test]
    fn an_identical_document_publishes_nothing() {
        let (manager, events) = manager();
        let revision = manager.snapshot().revision();
        assert_eq!(
            manager.apply(revision, Settings::default()).unwrap(),
            Applied::Unchanged(revision)
        );
        assert_eq!(manager.snapshot().revision(), revision);
        assert!(events.try_recv().is_none());
    }

    #[test]
    fn a_stale_revision_is_refused() {
        let (manager, events) = manager();
        let old = manager.snapshot().revision();
        let mut next = Settings::default();
        next.network.port = 1;
        manager.apply(old, next.clone()).unwrap();
        next.network.port = 2;
        let error = manager.apply(old, next).unwrap_err();
        assert_eq!(error.code(), "config.stale_revision");
        assert_eq!(manager.snapshot().settings().network.port, 1);
        assert_eq!(events.len(), 1);
    }

    #[test]
    fn restart_stays_pending_until_the_startup_value_is_restored() {
        let (manager, events) = manager();
        assert_eq!(manager.restart_pending(), Vec::<&str>::new());
        let mut next = Settings::default();
        next.network.port = 1;
        manager.apply(manager.snapshot().revision(), next).unwrap();
        assert_eq!(manager.restart_pending(), ["network.port"]);
        assert_eq!(manager.startup().network.port, crate::DEFAULT_PORT);
        manager
            .apply(manager.snapshot().revision(), Settings::default())
            .unwrap();
        assert_eq!(manager.restart_pending(), Vec::<&str>::new());
        let flags: Vec<bool> = std::iter::from_fn(|| events.try_recv())
            .map(|d| d.event.restart_pending())
            .collect();
        assert_eq!(flags, [true, false]);
    }

    #[test]
    fn revision_tokens_parse_back_and_differ_between_starts() {
        let revision = manager().0.snapshot().revision();
        assert_eq!(revision.to_string().parse::<Revision>(), Ok(revision));
        for bad in [
            "",
            "abc",
            "0000000000000abc-",
            "abc-1",
            "0000000000000abc-x",
            "zzzzzzzzzzzzzzzz-1",
        ] {
            assert_eq!(bad.parse::<Revision>(), Err(RevisionParseError), "{bad}");
        }
        let a = ConfigManager::with_start(
            1,
            Settings::default(),
            EventBus::new(),
            Validator::default(),
            None,
        );
        let b = ConfigManager::with_start(
            2,
            Settings::default(),
            EventBus::new(),
            Validator::default(),
            None,
        );
        assert_ne!(a.snapshot().revision(), b.snapshot().revision());
    }

    #[test]
    fn readers_keep_their_snapshot_while_writers_replace_it() {
        let (manager, _events) = manager();
        let manager = Arc::new(manager);
        let reader = manager.snapshot();
        let writers: Vec<_> = (0..4_u16)
            .map(|i| {
                let manager = Arc::clone(&manager);
                std::thread::spawn(move || {
                    for port in 1..=50_u16 {
                        let mut next = Settings::default();
                        next.network.port = i * 1000 + port;
                        // A stale revision between threads is the expected outcome, not a failure.
                        let _ = manager.apply(manager.snapshot().revision(), next);
                    }
                })
            })
            .collect();
        for writer in writers {
            writer.join().unwrap();
        }
        assert_eq!(reader.settings(), &Settings::default());
        assert!(manager.snapshot().revision().sequence() > 1);
    }
}
