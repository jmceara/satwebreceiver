// SPDX-License-Identifier: GPL-3.0-or-later

//! The threads that hash and verify passwords. Argon2id is deliberately slow and takes memory, so
//! it never runs on an asynchronous runtime worker, an acquisition thread or a signal processing
//! thread: a fixed number of `Service` threads (2 by default, `authentication.md`) take the work
//! from a bounded queue. A full queue refuses at once ([`AuthError::Busy`]): sign-in attempts can
//! neither exhaust memory nor delay a reception.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use async_channel::{Receiver, Sender, TrySendError};
use swr_core::{StopToken, ThreadHandle, ThreadManager, ThreadRole, ThreadSpec};

use crate::error::AuthError;

/// Threads that hash passwords at the same time.
pub const DEFAULT_WORKERS: usize = 2;
/// Hashing requests waiting at most.
pub const DEFAULT_QUEUE: usize = 8;

type Job = Box<dyn FnOnce() + Send>;

/// A fixed set of hashing threads fed by a bounded queue.
pub struct HashPool {
    queue: Sender<Job>,
    handles: Mutex<Vec<ThreadHandle>>,
}

impl std::fmt::Debug for HashPool {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("HashPool")
            .field("waiting", &self.queue.len())
            .finish_non_exhaustive()
    }
}

impl HashPool {
    /// Starts `workers` threads (at least one) with a queue of `capacity` requests.
    ///
    /// # Errors
    ///
    /// [`AuthError::Failed`] when a thread cannot be created.
    pub fn start(
        threads: &ThreadManager,
        workers: usize,
        capacity: usize,
    ) -> Result<Self, AuthError> {
        let (queue, jobs): (Sender<Job>, Receiver<Job>) = async_channel::bounded(capacity.max(1));
        let mut handles = Vec::new();
        for index in 0..workers.max(1) {
            let jobs = jobs.clone();
            let spec = ThreadSpec::new(format!("swr-auth-hash-{index}"), ThreadRole::Service);
            let spawned = threads.spawn(spec, move |stop: &StopToken| {
                while !stop.is_stopped() {
                    match jobs.recv_blocking() {
                        Ok(job) => job(),
                        Err(_) => break,
                    }
                }
                Ok(())
            });
            let Ok(handle) = spawned else {
                queue.close();
                return Err(AuthError::Failed("hashing thread"));
            };
            handles.push(handle);
        }
        Ok(Self {
            queue,
            handles: Mutex::new(handles),
        })
    }

    /// Runs `work` on a hashing thread and awaits its result, without blocking the caller.
    ///
    /// # Errors
    ///
    /// [`AuthError::Busy`] when the queue is full; [`AuthError::Unavailable`] after
    /// [`HashPool::shutdown`].
    pub async fn run<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (reply, answer) = async_channel::bounded(1);
        let job: Job = Box::new(move || {
            // The caller may have gone; the result is then dropped.
            let _ = reply.try_send(work());
        });
        match self.queue.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(AuthError::Busy),
            Err(TrySendError::Closed(_)) => return Err(AuthError::Unavailable),
        }
        answer.recv().await.map_err(|_| AuthError::Unavailable)
    }

    /// Runs `work` on a hashing thread and waits for it, for a caller that is not on a runtime
    /// (the command line).
    ///
    /// # Errors
    ///
    /// As [`HashPool::run`].
    pub fn run_blocking<T, F>(&self, work: F) -> Result<T, AuthError>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let (reply, answer) = async_channel::bounded(1);
        let job: Job = Box::new(move || {
            let _ = reply.try_send(work());
        });
        match self.queue.try_send(job) {
            Ok(()) => {}
            Err(TrySendError::Full(_)) => return Err(AuthError::Busy),
            Err(TrySendError::Closed(_)) => return Err(AuthError::Unavailable),
        }
        answer.recv_blocking().map_err(|_| AuthError::Unavailable)
    }

    /// Refuses new work, lets the queued work finish and joins the threads within `deadline`.
    /// Returns whether every thread stopped.
    pub fn shutdown(&self, deadline: Duration) -> bool {
        self.queue.close();
        let started = Instant::now();
        let handles: Vec<ThreadHandle> =
            std::mem::take(&mut *self.handles.lock().unwrap_or_else(PoisonError::into_inner));
        handles.iter().all(|handle| {
            let left = deadline.saturating_sub(started.elapsed());
            handle.join_timeout(left).is_some()
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn work_runs_on_the_pool_and_a_full_queue_refuses_at_once() {
        let threads = ThreadManager::new();
        let pool = HashPool::start(&threads, 1, 1).unwrap();
        let rt = tokio::runtime::Builder::new_current_thread()
            .build()
            .unwrap();
        let name = rt
            .block_on(pool.run(|| std::thread::current().name().map(str::to_owned)))
            .unwrap();
        assert_eq!(name.as_deref(), Some("swr-auth-hash-0"));

        // One job running, one waiting: the third is refused without waiting.
        let (release, gate) = async_channel::bounded::<()>(1);
        let (started, running) = async_channel::bounded::<()>(1);
        assert_eq!(pool.run_blocking(|| 7), Ok(7));
        pool.queue
            .try_send(Box::new(move || {
                let _ = started.try_send(());
                let _ = gate.recv_blocking();
            }))
            .ok()
            .unwrap();
        running.recv_blocking().unwrap();
        pool.queue.try_send(Box::new(|| {})).ok().unwrap();
        assert_eq!(rt.block_on(pool.run(|| ())), Err(AuthError::Busy));
        release.send_blocking(()).unwrap();
        assert!(pool.shutdown(Duration::from_secs(5)));
        assert_eq!(rt.block_on(pool.run(|| ())), Err(AuthError::Unavailable));
        let _ = threads.shutdown(Duration::from_secs(5));
    }
}
