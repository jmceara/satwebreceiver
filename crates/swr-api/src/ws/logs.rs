// SPDX-License-Identifier: GPL-3.0-or-later

//! The `logs.entries` channel (task 156): the log entries as they are recorded, filtered on the
//! server for each client.
//!
//! The logging system keeps a bounded buffer of recent entries and a lossy subscription to it. The
//! publisher here reads that subscription and, at most once per interval (the interface update
//! interval of the profile), turns what arrived into one message per client holding only the
//! entries that client's filter selects. So the message rate is bounded by the interval whatever
//! the rate of the log, and the cost of a client that asks for little is little.
//!
//! Nothing here can slow the log: the subscription drops its oldest entries when the publisher
//! lags (the gap in the sequence numbers is reported as `skipped`), and a client that does not
//! read loses its oldest messages in its own queue (the `dropped` count of the envelope).
//! Subscribing needs `logs.view`; the `Security` category is left out unless the subject also
//! holds `logs.security`.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, SystemTime};

use serde_json::{Map, Value};
use swr_core::{ChannelEvent, ShutdownSignal};
use swr_logging::query::{Filter, MAX_TEXT_CHARS, Prepared};
use swr_logging::{Category, Entry, RecentBuffer, json_line, level_from_name};

use crate::ws::channels::DropPolicy;
use crate::ws::protocol::{FieldProblem, WsError};
use crate::ws::queue::ClientQueue;

/// Entries the publisher may have waiting before the oldest are lost.
const SUBSCRIPTION_CAPACITY: usize = 2048;
/// Most entries of one batch; what is left goes with the next one.
const MAX_BATCH: usize = 256;
/// Largest message sent to a client, in bytes; entries that do not fit are counted as skipped.
pub(crate) const MAX_MESSAGE_BYTES: usize = 192 * 1024;
/// Most categories a subscription may name.
const MAX_CATEGORIES: usize = Category::ALL.len();

/// The filter of a subscription, from its parameters:
/// `{"categories": ["SDR", ...], "level": "warning", "text": "..."}`, all optional.
pub(crate) fn parse_params(
    params: Option<&Map<String, Value>>,
    hide_security: bool,
) -> Result<Filter, WsError> {
    let mut filter = Filter {
        hide_security,
        ..Filter::default()
    };
    let Some(params) = params else {
        return Ok(filter);
    };
    let invalid =
        |field: &'static str| WsError::MalformedMessage(vec![FieldProblem::invalid(field)]);
    for (key, value) in params {
        match key.as_str() {
            "categories" => {
                let list = value.as_array().ok_or_else(|| invalid("params"))?;
                if list.len() > MAX_CATEGORIES {
                    return Err(invalid("params"));
                }
                for item in list {
                    let category = item
                        .as_str()
                        .and_then(Category::from_name)
                        .ok_or_else(|| invalid("params"))?;
                    if !filter.categories.contains(&category) {
                        filter.categories.push(category);
                    }
                }
            }
            "level" => {
                filter.min_level = Some(
                    value
                        .as_str()
                        .and_then(level_from_name)
                        .ok_or_else(|| invalid("params"))?,
                );
            }
            "text" => {
                let text = value.as_str().ok_or_else(|| invalid("params"))?;
                if text.chars().count() > MAX_TEXT_CHARS || text.chars().any(char::is_control) {
                    return Err(invalid("params"));
                }
                filter.text = (!text.is_empty()).then(|| text.to_owned());
            }
            _ => return Err(invalid("params")),
        }
    }
    Ok(filter)
}

struct Route {
    queue: Arc<ClientQueue>,
    name: Arc<str>,
    filter: Prepared,
}

/// The routes of the clients subscribed to the channel, fed from the recent-entries buffer.
#[derive(Clone)]
pub(crate) struct LogRoutes {
    inner: Arc<Inner>,
}

struct Inner {
    buffer: Arc<RecentBuffer>,
    routes: Mutex<HashMap<u64, Route>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl LogRoutes {
    pub(crate) fn new(buffer: Arc<RecentBuffer>) -> Self {
        Self {
            inner: Arc::new(Inner {
                buffer,
                routes: Mutex::new(HashMap::new()),
            }),
        }
    }

    pub(crate) fn add(
        &self,
        client: u64,
        queue: Arc<ClientQueue>,
        name: Arc<str>,
        filter: &Filter,
    ) {
        lock(&self.inner.routes).insert(
            client,
            Route {
                queue,
                name,
                filter: filter.prepared(),
            },
        );
    }

    pub(crate) fn remove(&self, client: u64) {
        lock(&self.inner.routes).remove(&client);
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        lock(&self.inner.routes).len()
    }

    /// Queues the entries of `batch` each client's filter selects, one message per client.
    /// `skipped` entries were lost before the batch.
    pub(crate) fn dispatch(&self, batch: &[Arc<Entry>], skipped: u64) {
        let routes = lock(&self.inner.routes);
        if routes.is_empty() {
            return;
        }
        // Each entry is rendered once, for every client that wants it.
        let lines: Vec<String> = batch.iter().map(|entry| json_line(entry)).collect();
        let time = SystemTime::now();
        for route in routes.values() {
            let mut body = String::from("{\"entries\":[");
            let mut count = 0usize;
            let mut over = 0u64;
            for (entry, line) in batch.iter().zip(&lines) {
                if !route.filter.matches(entry) {
                    continue;
                }
                if body.len() + line.len() + 64 > MAX_MESSAGE_BYTES {
                    over += 1;
                    continue;
                }
                if count > 0 {
                    body.push(',');
                }
                body.push_str(line);
                count += 1;
            }
            if count == 0 {
                continue;
            }
            // Writing to a string does not fail.
            let _ = write!(body, "],\"skipped\":{}}}", skipped + over);
            route.queue.push(
                DropPolicy::DropOldest,
                ChannelEvent::new(Arc::clone(&route.name), time, body),
            );
        }
    }

    pub(crate) fn subscribe(&self) -> swr_logging::Subscription {
        self.inner.buffer.subscribe(SUBSCRIPTION_CAPACITY)
    }
}

/// Reads the subscription and dispatches a batch at most once per `interval`, until `shutdown`.
pub(crate) async fn run(routes: LogRoutes, shutdown: ShutdownSignal, interval: Duration) {
    let subscription = routes.subscribe();
    let mut expected: Option<u64> = None;
    loop {
        let first = tokio::select! {
            biased;
            () = shutdown.wait() => return,
            first = subscription.next() => first,
        };
        let Some(first) = first else { return };
        tokio::select! {
            biased;
            () = shutdown.wait() => return,
            () = tokio::time::sleep(interval) => {}
        }
        let mut batch = vec![first];
        while batch.len() < MAX_BATCH {
            match subscription.try_next() {
                Some(entry) => batch.push(entry),
                None => break,
            }
        }
        // Entries the subscription dropped leave a gap in the sequence.
        let mut skipped = 0u64;
        for entry in &batch {
            if let Some(next) = expected
                && entry.seq > next
            {
                skipped += entry.seq - next;
            }
            expected = Some(entry.seq + 1);
        }
        routes.dispatch(&batch, skipped);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::limits::WsLimits;
    use crate::ws::channels::LOGS_CHANNEL;
    use crate::ws::stats::WsCounters;
    use swr_logging::__tracing::Level;

    fn entry(seq: u64, category: Category, level: Level, message: &str) -> Arc<Entry> {
        Arc::new(Entry {
            seq,
            timestamp: "2026-11-11T10:00:00Z".to_owned(),
            level,
            category,
            message: message.to_owned(),
            fields: Vec::new(),
        })
    }

    fn queue() -> Arc<ClientQueue> {
        let queue = Arc::new(ClientQueue::new(
            WsLimits::default().queue_capacity,
            Arc::new(WsCounters::default()),
        ));
        queue.add_channel(&Arc::from(LOGS_CHANNEL));
        queue
    }

    fn params(text: &str) -> Map<String, Value> {
        serde_json::from_str::<Value>(text)
            .unwrap()
            .as_object()
            .unwrap()
            .clone()
    }

    #[test]
    fn parameters_are_validated() {
        let ok = parse_params(
            Some(&params(
                r#"{"categories":["SDR","Image","SDR"],"level":"warning","text":"abc"}"#,
            )),
            true,
        )
        .unwrap();
        assert_eq!(ok.categories, [Category::Sdr, Category::Image]);
        assert_eq!(ok.min_level, Some(Level::WARN));
        assert_eq!(ok.text.as_deref(), Some("abc"));
        assert!(ok.hide_security);
        assert!(!parse_params(None, false).unwrap().hide_security);
        for bad in [
            r#"{"categories":"SDR"}"#,
            r#"{"categories":["Nope"]}"#,
            r#"{"level":"loud"}"#,
            r#"{"text":5}"#,
            r#"{"other":1}"#,
        ] {
            assert!(parse_params(Some(&params(bad)), false).is_err(), "{bad}");
        }
        let long = format!(r#"{{"text":"{}"}}"#, "x".repeat(MAX_TEXT_CHARS + 1));
        assert!(parse_params(Some(&params(&long)), false).is_err());
    }

    #[test]
    fn each_client_receives_only_what_its_filter_selects() {
        let (_layer, handle) = swr_logging::build(swr_logging::LogSettings {
            console: false,
            ..swr_logging::LogSettings::default()
        })
        .unwrap();
        let routes = LogRoutes::new(handle.buffer());
        let all = queue();
        let errors = queue();
        let no_security = queue();
        let name: Arc<str> = Arc::from(LOGS_CHANNEL);
        routes.add(1, Arc::clone(&all), Arc::clone(&name), &Filter::default());
        routes.add(
            2,
            Arc::clone(&errors),
            Arc::clone(&name),
            &Filter {
                min_level: Some(Level::ERROR),
                ..Filter::default()
            },
        );
        routes.add(
            3,
            Arc::clone(&no_security),
            Arc::clone(&name),
            &Filter {
                hide_security: true,
                ..Filter::default()
            },
        );
        routes.dispatch(
            &[
                entry(1, Category::Sdr, Level::INFO, "plain"),
                entry(2, Category::Security, Level::ERROR, "denied"),
            ],
            3,
        );
        let read = |q: &Arc<ClientQueue>| -> Option<Value> {
            q.pop()
                .map(|out| serde_json::from_str(out.event.data()).unwrap())
        };
        let everything = read(&all).unwrap();
        assert_eq!(everything["entries"].as_array().unwrap().len(), 2);
        assert_eq!(everything["skipped"], 3);
        let only_errors = read(&errors).unwrap();
        assert_eq!(only_errors["entries"][0]["message"], "denied");
        assert_eq!(only_errors["entries"].as_array().unwrap().len(), 1);
        let hidden = read(&no_security).unwrap();
        assert_eq!(hidden["entries"].as_array().unwrap().len(), 1);
        assert_eq!(hidden["entries"][0]["category"], "SDR");
        assert!(!hidden.to_string().contains("denied"));
        routes.remove(1);
        assert_eq!(routes.len(), 2);
    }
}
