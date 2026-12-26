// SPDX-License-Identifier: GPL-3.0-or-later

//! Thread facilities of the reception path (task 060): named dedicated threads with a role, a
//! best-effort priority and an optional core, supervised (panic isolation, restart policy), stopped
//! together with a bounded wait, and listed in a registry for diagnostics.
//!
//! Acquisition and DSP threads are created only through [`ThreadManager::spawn`]. Nothing here needs
//! privileges: a refused priority or affinity is recorded and reported once per role, never fatal.
//! `swr-core` does not log; the composition root subscribes to [`ThreadManager::events`] and logs.
//!
//! Model: `docs/architecture/threading.md`; API: `docs/modules/swr-core.md#thread-management`.

mod os;
mod stop;

use std::collections::BTreeMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use crate::event_bus::{EventBus, Subscription};

use os::{NativeOs, ThreadOs};

pub use stop::StopToken;

/// Role of a dedicated thread: decides its priority level.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ThreadRole {
    /// SDR acquisition: elevated priority, best effort.
    Acquisition,
    /// Signal and decode segments of a pipeline: normal priority.
    Dsp,
    /// Storage writer: normal priority.
    Storage,
    /// Other service threads (device worker, discovery, log writer): normal priority.
    Service,
    /// Secondary work (spectrum tap, IQ recorder, image workers): lowered priority.
    LowPriority,
}

impl ThreadRole {
    /// Every role.
    pub const ALL: [Self; 5] = [
        Self::Acquisition,
        Self::Dsp,
        Self::Storage,
        Self::Service,
        Self::LowPriority,
    ];

    /// Stable `snake_case` identifier.
    #[must_use]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Acquisition => "acquisition",
            Self::Dsp => "dsp",
            Self::Storage => "storage",
            Self::Service => "service",
            Self::LowPriority => "low_priority",
        }
    }

    /// Priority level requested for the role.
    #[must_use]
    pub fn priority(self) -> PriorityLevel {
        match self {
            Self::Acquisition => PriorityLevel::Elevated,
            Self::Dsp | Self::Storage | Self::Service => PriorityLevel::Normal,
            Self::LowPriority => PriorityLevel::Lowered,
        }
    }
}

/// Priority level of a thread, mapped per system (`docs/modules/swr-core.md#thread-management`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum PriorityLevel {
    /// The system default; nothing is requested.
    Normal,
    /// Above the default.
    Elevated,
    /// Below the default.
    Lowered,
}

/// What became of a request to the system (priority or affinity).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Applied {
    /// Nothing was requested.
    NotRequested,
    /// The system applied it.
    Applied,
    /// The system refused it; the thread runs without it.
    Denied(String),
}

/// What a supervised thread does after its body ended with a panic or an error.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RestartPolicy {
    /// The thread ends.
    Never,
    /// The body is run again up to `max_restarts` times, waiting `initial_backoff`, then twice as
    /// long each time up to `max_backoff`. The wait ends early on a stop request.
    Limited {
        /// Most restarts.
        max_restarts: u32,
        /// Wait before the first restart.
        initial_backoff: Duration,
        /// Longest wait.
        max_backoff: Duration,
    },
}

impl RestartPolicy {
    fn backoff(self, restart: u32) -> Option<Duration> {
        match self {
            Self::Never => None,
            Self::Limited {
                max_restarts,
                initial_backoff,
                max_backoff,
            } => (restart < max_restarts).then(|| {
                initial_backoff
                    .saturating_mul(1u32 << restart.min(16))
                    .min(max_backoff)
            }),
        }
    }
}

/// Description of a thread to start.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadSpec {
    /// Name, `swr-<context>[-<instance>]` (`threading.md`). Linux shows its first 15 bytes.
    pub name: String,
    /// Role (priority).
    pub role: ThreadRole,
    /// Stack size in bytes; `None` for the standard library default.
    pub stack_size: Option<usize>,
    /// Logical core to restrict the thread to; `None` (the default) leaves it to the system.
    pub core: Option<usize>,
    /// Restart policy.
    pub restart: RestartPolicy,
}

impl ThreadSpec {
    /// A thread of a role, with the defaults: standard stack, no core, no restart.
    #[must_use]
    pub fn new(name: impl Into<String>, role: ThreadRole) -> Self {
        Self {
            name: name.into(),
            role,
            stack_size: None,
            core: None,
            restart: RestartPolicy::Never,
        }
    }

    /// Sets the stack size.
    #[must_use]
    pub fn stack_size(mut self, bytes: usize) -> Self {
        self.stack_size = Some(bytes);
        self
    }

    /// Restricts the thread to one logical core.
    #[must_use]
    pub fn core(mut self, core: usize) -> Self {
        self.core = Some(core);
        self
    }

    /// Sets the restart policy.
    #[must_use]
    pub fn restart(mut self, policy: RestartPolicy) -> Self {
        self.restart = policy;
        self
    }
}

/// How one run of a thread body ended.
pub type BodyResult = Result<(), String>;

/// State of a registered thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ThreadState {
    /// The body runs.
    Running,
    /// Waiting before a restart.
    Restarting,
    /// The body returned `Ok` (or returned after a stop request).
    Finished,
    /// The body failed or panicked and no restart is left.
    Failed,
}

/// Registry entry of a thread, for diagnostics.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadInfo {
    /// Identifier given by the manager, unique for its life.
    pub id: u64,
    /// Name.
    pub name: Arc<str>,
    /// Role.
    pub role: ThreadRole,
    /// State.
    pub state: ThreadState,
    /// Outcome of the priority request.
    pub priority: Applied,
    /// Outcome of the core request.
    pub affinity: Applied,
    /// Restarts made so far.
    pub restarts: u32,
    /// Message of the last failure or panic.
    pub last_failure: Option<String>,
    /// When the thread started.
    pub started: Instant,
}

/// What happened to a supervised thread. Published on the manager's event bus.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadEvent {
    /// Thread identifier.
    pub id: u64,
    /// Thread name.
    pub name: Arc<str>,
    /// Role.
    pub role: ThreadRole,
    /// What happened.
    pub kind: ThreadEventKind,
}

/// Kind of a [`ThreadEvent`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ThreadEventKind {
    /// The thread runs; priority and affinity outcomes.
    Started {
        /// Outcome of the priority request.
        priority: Applied,
        /// Outcome of the core request.
        affinity: Applied,
    },
    /// The system refused the role's priority. Published once per role and manager (log it once).
    PriorityDenied {
        /// The system's reason.
        reason: String,
    },
    /// The body panicked (an error, with the role).
    Panicked {
        /// Panic message.
        message: String,
    },
    /// The body returned an error.
    Failed {
        /// Error message.
        message: String,
    },
    /// The body is run again after `backoff`.
    Restarting {
        /// Restart number, from 1.
        attempt: u32,
        /// Wait before it.
        backoff: Duration,
    },
    /// No restart left: the thread ends failed.
    GaveUp,
    /// The thread ended normally.
    Finished,
}

/// Result of [`ThreadManager::shutdown`].
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShutdownReport {
    /// Threads that ended within the time and were joined.
    pub stopped: Vec<Arc<str>>,
    /// Threads still running at the deadline (detached, reported).
    pub stragglers: Vec<Arc<str>>,
}

impl ShutdownReport {
    /// Whether every thread stopped in time.
    #[must_use]
    pub fn is_clean(&self) -> bool {
        self.stragglers.is_empty()
    }
}

/// Errors of [`ThreadManager::spawn`].
#[derive(Debug)]
pub enum SpawnError {
    /// The manager is shutting down.
    ShuttingDown,
    /// The system could not create the thread.
    Os(std::io::Error),
}

impl std::fmt::Display for SpawnError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::ShuttingDown => f.write_str("the thread manager is shutting down"),
            Self::Os(error) => write!(f, "the system could not create the thread: {error}"),
        }
    }
}

impl std::error::Error for SpawnError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::ShuttingDown => None,
            Self::Os(error) => Some(error),
        }
    }
}

struct Entry {
    info: ThreadInfo,
    stop: StopToken,
    join: Option<JoinHandle<()>>,
}

struct Inner {
    os: Box<dyn ThreadOs>,
    entries: Mutex<BTreeMap<u64, Entry>>,
    next_id: Mutex<u64>,
    /// Roles whose priority denial was already published.
    denied_roles: Mutex<Vec<ThreadRole>>,
    events: EventBus<ThreadEvent>,
    shutting_down: StopToken,
}

/// Creates, supervises, lists and stops the dedicated threads. Cloning shares the manager.
#[derive(Clone)]
pub struct ThreadManager {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for ThreadManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThreadManager")
            .field("threads", &self.entries().len())
            .finish_non_exhaustive()
    }
}

impl Default for ThreadManager {
    fn default() -> Self {
        Self::new()
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn panic_message(payload: &(dyn std::any::Any + Send)) -> String {
    payload
        .downcast_ref::<&str>()
        .map(|s| (*s).to_owned())
        .or_else(|| payload.downcast_ref::<String>().cloned())
        .unwrap_or_else(|| "panic with a non-text payload".to_owned())
}

impl ThreadManager {
    /// A manager over the real system calls.
    #[must_use]
    pub fn new() -> Self {
        Self::with_os(Box::new(NativeOs))
    }

    pub(crate) fn with_os(os: Box<dyn ThreadOs>) -> Self {
        Self {
            inner: Arc::new(Inner {
                os,
                entries: Mutex::new(BTreeMap::new()),
                next_id: Mutex::new(1),
                denied_roles: Mutex::new(Vec::new()),
                events: EventBus::new(),
                shutting_down: StopToken::new(),
            }),
        }
    }

    fn entries(&self) -> MutexGuard<'_, BTreeMap<u64, Entry>> {
        lock(&self.inner.entries)
    }

    /// Subscribes to the thread events (bounded, lossy per subscriber).
    #[must_use]
    pub fn events(&self, capacity: usize) -> Subscription<ThreadEvent> {
        self.inner.events.subscribe(capacity)
    }

    /// Starts a supervised thread running `body` until it returns `Ok`, or fails with no restart
    /// left, or returns after its stop token was triggered. `body` receives the thread's stop token
    /// and is called again on each restart.
    ///
    /// # Errors
    ///
    /// `ShuttingDown` after [`ThreadManager::shutdown`]; `Os` when the system cannot create the
    /// thread.
    pub fn spawn<F>(&self, spec: ThreadSpec, body: F) -> Result<ThreadHandle, SpawnError>
    where
        F: FnMut(&StopToken) -> BodyResult + Send + 'static,
    {
        if self.inner.shutting_down.is_stopped() {
            return Err(SpawnError::ShuttingDown);
        }
        let id = {
            let mut next = lock(&self.inner.next_id);
            let id = *next;
            *next += 1;
            id
        };
        let name: Arc<str> = Arc::from(spec.name.as_str());
        let stop = StopToken::new();
        let info = ThreadInfo {
            id,
            name: Arc::clone(&name),
            role: spec.role,
            state: ThreadState::Running,
            priority: Applied::NotRequested,
            affinity: Applied::NotRequested,
            restarts: 0,
            last_failure: None,
            started: Instant::now(),
        };
        // Registered before the thread starts, so it is always visible to shutdown.
        self.entries().insert(
            id,
            Entry {
                info,
                stop: stop.clone(),
                join: None,
            },
        );
        let mut builder = thread::Builder::new().name(spec.name.clone());
        if let Some(bytes) = spec.stack_size {
            builder = builder.stack_size(bytes);
        }
        let manager = self.clone();
        let thread_stop = stop.clone();
        match builder.spawn(move || manager.supervise(id, &spec, &thread_stop, body)) {
            Ok(join) => {
                if let Some(entry) = self.entries().get_mut(&id) {
                    entry.join = Some(join);
                }
                Ok(ThreadHandle {
                    id,
                    name,
                    stop,
                    manager: self.clone(),
                })
            }
            Err(error) => {
                self.entries().remove(&id);
                Err(SpawnError::Os(error))
            }
        }
    }

    fn update(&self, id: u64, change: impl FnOnce(&mut ThreadInfo)) {
        if let Some(entry) = self.entries().get_mut(&id) {
            change(&mut entry.info);
        }
    }

    fn publish(&self, id: u64, spec: &ThreadSpec, kind: ThreadEventKind) {
        self.inner.events.publish(ThreadEvent {
            id,
            name: Arc::from(spec.name.as_str()),
            role: spec.role,
            kind,
        });
    }

    /// Runs on the new thread: applies priority and core, then runs and supervises the body.
    fn supervise<F>(&self, id: u64, spec: &ThreadSpec, stop: &StopToken, mut body: F)
    where
        F: FnMut(&StopToken) -> BodyResult,
    {
        let priority = match spec.role.priority() {
            PriorityLevel::Normal => Applied::NotRequested,
            // The suites of other crates keep every thread at normal priority (task 456); the unit
            // tests of this one see the request, which goes to their fake system.
            PriorityLevel::Lowered if cfg!(all(feature = "test-support", not(test))) => {
                Applied::Applied
            }
            level => match self.inner.os.set_priority(level) {
                Ok(()) => Applied::Applied,
                Err(reason) => Applied::Denied(reason),
            },
        };
        let affinity = match spec.core {
            None => Applied::NotRequested,
            Some(core) => match self.inner.os.set_affinity(core) {
                Ok(()) => Applied::Applied,
                Err(reason) => Applied::Denied(reason),
            },
        };
        self.update(id, |info| {
            info.priority = priority.clone();
            info.affinity = affinity.clone();
        });
        if let Applied::Denied(reason) = &priority {
            let first = {
                let mut roles = lock(&self.inner.denied_roles);
                let first = !roles.contains(&spec.role);
                if first {
                    roles.push(spec.role);
                }
                first
            };
            if first {
                self.publish(
                    id,
                    spec,
                    ThreadEventKind::PriorityDenied {
                        reason: reason.clone(),
                    },
                );
            }
        }
        self.publish(id, spec, ThreadEventKind::Started { priority, affinity });

        let mut restarts = 0u32;
        loop {
            let outcome = match catch_unwind(AssertUnwindSafe(|| body(stop))) {
                Ok(Ok(())) => None,
                Ok(Err(message)) => Some((false, message)),
                Err(payload) => Some((true, panic_message(payload.as_ref()))),
            };
            let Some((panicked, message)) = outcome else {
                self.update(id, |info| info.state = ThreadState::Finished);
                self.publish(id, spec, ThreadEventKind::Finished);
                return;
            };
            self.update(id, |info| info.last_failure = Some(message.clone()));
            let kind = if panicked {
                ThreadEventKind::Panicked { message }
            } else {
                ThreadEventKind::Failed { message }
            };
            self.publish(id, spec, kind);
            if stop.is_stopped() {
                self.update(id, |info| info.state = ThreadState::Finished);
                self.publish(id, spec, ThreadEventKind::Finished);
                return;
            }
            let Some(backoff) = spec.restart.backoff(restarts) else {
                self.update(id, |info| info.state = ThreadState::Failed);
                self.publish(id, spec, ThreadEventKind::GaveUp);
                return;
            };
            restarts += 1;
            self.update(id, |info| {
                info.state = ThreadState::Restarting;
                info.restarts = restarts;
            });
            self.publish(
                id,
                spec,
                ThreadEventKind::Restarting {
                    attempt: restarts,
                    backoff,
                },
            );
            if stop.wait_timeout(backoff) {
                self.update(id, |info| info.state = ThreadState::Finished);
                self.publish(id, spec, ThreadEventKind::Finished);
                return;
            }
            self.update(id, |info| info.state = ThreadState::Running);
        }
    }

    /// The registered threads, in start order: running ones and those that ended but were not
    /// joined yet.
    #[must_use]
    pub fn threads(&self) -> Vec<ThreadInfo> {
        self.entries().values().map(|e| e.info.clone()).collect()
    }

    /// Joins and forgets the threads that ended. Returns how many.
    #[allow(clippy::must_use_candidate)] // called for its effect; the count is informative
    pub fn reap(&self) -> usize {
        let ended: Vec<JoinHandle<()>> = {
            let mut entries = self.entries();
            let ids: Vec<u64> = entries
                .iter()
                .filter(|(_, e)| e.join.as_ref().is_some_and(JoinHandle::is_finished))
                .map(|(&id, _)| id)
                .collect();
            ids.iter()
                .filter_map(|id| entries.remove(id).and_then(|e| e.join))
                .collect()
        };
        let count = ended.len();
        for join in ended {
            let _ = join.join();
        }
        count
    }

    /// Coordinated shutdown: refuses new threads, triggers every stop token, then waits up to
    /// `timeout` in all for the threads to end. Threads that ended are joined and forgotten; the
    /// others are detached and reported as stragglers (they keep running until they notice).
    #[must_use]
    pub fn shutdown(&self, timeout: Duration) -> ShutdownReport {
        self.inner.shutting_down.stop();
        for entry in self.entries().values() {
            entry.stop.stop();
        }
        let deadline = Instant::now() + timeout;
        loop {
            let all_ended = self
                .entries()
                .values()
                .all(|e| e.join.as_ref().is_some_and(JoinHandle::is_finished));
            if all_ended || Instant::now() >= deadline {
                break;
            }
            thread::sleep(Duration::from_millis(2));
        }
        let entries = std::mem::take(&mut *self.entries());
        let mut report = ShutdownReport::default();
        for (_, entry) in entries {
            match entry.join {
                Some(join) if join.is_finished() => {
                    let _ = join.join();
                    report.stopped.push(entry.info.name);
                }
                // Not started yet by the system, or still running: a straggler.
                _ => report.stragglers.push(entry.info.name),
            }
        }
        report
    }
}

/// Handle of a started thread: stop it, wait for it, read its registry entry.
#[derive(Clone)]
pub struct ThreadHandle {
    id: u64,
    name: Arc<str>,
    stop: StopToken,
    manager: ThreadManager,
}

impl std::fmt::Debug for ThreadHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ThreadHandle")
            .field("id", &self.id)
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

impl ThreadHandle {
    /// Identifier in the registry.
    #[must_use]
    pub fn id(&self) -> u64 {
        self.id
    }

    /// Name.
    #[must_use]
    pub fn name(&self) -> &str {
        &self.name
    }

    /// Asks the thread to stop (its stop token).
    pub fn stop(&self) {
        self.stop.stop();
    }

    /// The registry entry, while the thread is registered.
    #[must_use]
    pub fn info(&self) -> Option<ThreadInfo> {
        self.manager.entries().get(&self.id).map(|e| e.info.clone())
    }

    /// Waits up to `timeout` for the thread to end; joins and unregisters it if it did. Returns
    /// its last registry entry, or `None` if it is still running (or was already joined).
    #[must_use]
    pub fn join_timeout(&self, timeout: Duration) -> Option<ThreadInfo> {
        let deadline = Instant::now() + timeout;
        loop {
            let finished = self
                .manager
                .entries()
                .get(&self.id)
                .map(|e| e.join.as_ref().is_some_and(JoinHandle::is_finished))?;
            if finished {
                let entry = self.manager.entries().remove(&self.id)?;
                if let Some(join) = entry.join {
                    let _ = join.join();
                }
                return Some(entry.info);
            }
            if Instant::now() >= deadline {
                return None;
            }
            thread::sleep(Duration::from_millis(1));
        }
    }
}

#[cfg(test)]
mod tests;
