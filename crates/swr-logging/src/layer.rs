// SPDX-License-Identifier: GPL-3.0-or-later

//! The tracing layer, the build function and the handle.

use std::sync::Arc;
use std::time::Duration;

use time::OffsetDateTime;
use time::format_description::well_known::Rfc3339;
use tracing::field::{Field, Visit};
use tracing::level_filters::LevelFilter;
use tracing::{Event, Level, Metadata, Subscriber};
use tracing_subscriber::layer::{Context, Layer, SubscriberExt};

use crate::buffer::{
    Entry, MAX_FIELD_CHARS, MAX_FIELDS, MAX_MESSAGE_CHARS, RecentBuffer, truncate,
};
use crate::writer::{Queue, RotatingFile, Sink, Writer};
use crate::{Category, LogSettings, LoggingError};

/// Field names (substrings) whose values are never recorded.
const SENSITIVE_NAMES: [&str; 6] = [
    "password",
    "passwd",
    "token",
    "secret",
    "api_key",
    "credential",
];

pub(crate) fn is_sensitive_name(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    SENSITIVE_NAMES.iter().any(|s| lower.contains(s))
}

struct Shared {
    settings: LogSettings,
    buffer: Arc<RecentBuffer>,
    queue: Arc<Queue>,
}

impl Shared {
    fn record(
        &self,
        level: Level,
        category: Category,
        message: &str,
        fields: Vec<(String, String)>,
    ) {
        if level > self.settings.level_for(category) {
            return;
        }
        let timestamp = OffsetDateTime::now_utc()
            .format(&Rfc3339)
            .unwrap_or_else(|_| "unknown-time".to_owned());
        let entry = self.buffer.push(Entry {
            seq: 0,
            timestamp,
            level,
            category,
            message: truncate(&swr_core::redact_api_tokens(message), MAX_MESSAGE_CHARS),
            fields,
        });
        self.queue.push(entry);
    }
}

#[derive(Default)]
struct Collector {
    message: String,
    category: Option<Category>,
    fields: Vec<(String, String)>,
}

impl Collector {
    fn add(&mut self, name: &str, value: &str) {
        if self.fields.len() >= MAX_FIELDS {
            return;
        }
        let value = if is_sensitive_name(name) {
            swr_core::REDACTED.to_owned()
        } else {
            // An API token in a value (a path, an error text) is hidden whatever the field is
            // called; before the cut, so a cut cannot leave its start.
            truncate(&swr_core::redact_api_tokens(value), MAX_FIELD_CHARS)
        };
        self.fields.push((name.to_owned(), value));
    }
}

impl Visit for Collector {
    fn record_str(&mut self, field: &Field, value: &str) {
        match field.name() {
            "message" => value.clone_into(&mut self.message),
            "category" => self.category = Category::from_name(value),
            name => self.add(name, value),
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        match field.name() {
            "message" => self.message = format!("{value:?}"),
            "category" => {}
            name => self.add(name, &format!("{value:?}")),
        }
    }
}

/// The tracing layer that feeds the buffer and the writer.
pub struct LogLayer {
    shared: Arc<Shared>,
    max_level: Level,
}

impl<S: Subscriber> Layer<S> for LogLayer {
    fn enabled(&self, metadata: &Metadata<'_>, _ctx: Context<'_, S>) -> bool {
        *metadata.level() <= self.max_level
    }

    fn max_level_hint(&self) -> Option<LevelFilter> {
        Some(LevelFilter::from_level(self.max_level))
    }

    fn on_event(&self, event: &Event<'_>, _ctx: Context<'_, S>) {
        let mut collector = Collector::default();
        event.record(&mut collector);
        // Events from libraries carry no category and belong to System.
        let category = collector.category.unwrap_or(Category::System);
        self.shared.record(
            *event.metadata().level(),
            category,
            &collector.message,
            collector.fields,
        );
    }
}

/// Access to the buffer and the statistics, and the way to stop the writer.
pub struct LogHandle {
    shared: Arc<Shared>,
    writer: Writer,
}

impl LogHandle {
    /// The recent-entries buffer.
    #[must_use]
    pub fn buffer(&self) -> Arc<RecentBuffer> {
        Arc::clone(&self.shared.buffer)
    }

    /// Entries dropped because the writer queue was full.
    #[must_use]
    pub fn dropped_entries(&self) -> u64 {
        self.shared.queue.dropped()
    }

    /// Writes the pending entries and stops the writer, waiting at most `timeout`. Returns
    /// `false` when the timeout expired first. Reports the dropped count when it is not zero.
    pub fn shutdown(&self, timeout: Duration) -> bool {
        let dropped = self.dropped_entries();
        if dropped > 0 {
            self.shared.record(
                Level::WARN,
                Category::System,
                "log entries were dropped because the writer was too slow",
                vec![("dropped".to_owned(), dropped.to_string())],
            );
        }
        self.writer.shutdown(timeout)
    }
}

/// Builds the layer and its handle without installing anything globally.
///
/// An unusable log directory is not an error: the console keeps working and one `System` error
/// entry reports the condition.
///
/// # Errors
/// Returns an error when the writer thread cannot be started.
pub fn build(settings: LogSettings) -> Result<(LogLayer, LogHandle), LoggingError> {
    let settings = settings.sanitized();
    let (file, file_error) = match &settings.directory {
        Some(directory) => {
            match RotatingFile::open(directory, settings.max_file_bytes, settings.max_files) {
                Ok(file) => (Some(file), None),
                Err(error) => (None, Some(error.to_string())),
            }
        }
        None => (None, None),
    };
    let queue = Arc::new(Queue::new(settings.queue_capacity));
    let writer = Writer::start(
        Arc::clone(&queue),
        Sink {
            console: settings.console,
            file,
        },
    )
    .map_err(LoggingError::WriterStart)?;
    let max_level = settings.most_verbose();
    let shared = Arc::new(Shared {
        buffer: Arc::new(RecentBuffer::new(settings.buffer_capacity)),
        queue,
        settings,
    });
    if let Some(reason) = file_error {
        shared.record(
            Level::ERROR,
            Category::System,
            "log files are unavailable, console output only",
            vec![("reason".to_owned(), truncate(&reason, MAX_FIELD_CHARS))],
        );
    }
    Ok((
        LogLayer {
            shared: Arc::clone(&shared),
            max_level,
        },
        LogHandle { shared, writer },
    ))
}

/// Installs the logging system as the global tracing subscriber.
///
/// # Errors
/// Returns an error when a subscriber is already installed or the writer cannot start.
pub fn init(settings: LogSettings) -> Result<LogHandle, LoggingError> {
    let (layer, handle) = build(settings)?;
    let subscriber = tracing_subscriber::registry().with(layer);
    if tracing::subscriber::set_global_default(subscriber).is_err() {
        handle.shutdown(Duration::from_secs(1));
        return Err(LoggingError::AlreadyInitialized);
    }
    Ok(handle)
}
