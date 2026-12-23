// SPDX-License-Identifier: GPL-3.0-or-later

//! The hub: who is connected, what each client is subscribed to, and the forwarding of events
//! from the event bus to the queues of the subscribed clients.
//!
//! The hub is the first subscriber of the event bus of `swr-core`. Producers publish to the bus
//! and never know the hub; the hub never waits for a client (it only pushes into bounded
//! queues).

use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde_json::{Map, Value};
use swr_core::{ChannelEvent, DegradationState, EventBus, Priority, ShutdownSignal, Subscription};
use swr_dsp::spectrum::Spectrum;
use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::task::JoinHandle;

use crate::limits::WsLimits;
use crate::ws::channels::{ChannelRegistry, DropPolicy, LOGS_CHANNEL, SPECTRUM_CHANNEL};
use crate::ws::logs::{self, LogRoutes};
use crate::ws::protocol::{FieldProblem, WsError};
use crate::ws::queue::ClientQueue;
use crate::ws::spectrum::{
    FRAME_QUEUE, Route, SpectrumRoutes, SpectrumStats, parse_params, refusal,
};
use crate::ws::stats::{DropReason, WsCounters, WsStats};

/// Why a connection was not admitted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Refusal {
    /// As many clients as the limit allow are connected.
    ConnectionLimit,
    /// The user of the session has as many connections as allowed (task 120).
    UserLimit,
    /// The client address has as many connections as allowed (task 120).
    AddressLimit,
    /// The application is stopping.
    ShuttingDown,
}

impl Refusal {
    /// The name in the log.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Self::ConnectionLimit => "connection_limit",
            Self::UserLimit => "user_limit",
            Self::AddressLimit => "address_limit",
            Self::ShuttingDown => "shutting_down",
        }
    }
}

/// Who a connection belongs to, as the connection limits and the continuous authorization need
/// it (task 120). The user and session are `None` while authentication is not active.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Identity {
    /// The user of the session of the handshake.
    pub(crate) user_id: Option<i64>,
    /// The public identifier of that session (never the token).
    pub(crate) session_id: Option<i64>,
    /// The client address (the one a trusted proxy reported, or the peer); `None` when unknown.
    pub(crate) address: Option<IpAddr>,
}

/// Why the server ends a connection that did nothing wrong (task 120).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ForcedClose {
    /// The session of the handshake ended: sign-out, expiry, revocation, the user disabled,
    /// deleted or given another role, or the password changed elsewhere.
    SessionEnded,
    /// The session was replaced by a new one for the same browser (own password change): the
    /// client reconnects with its new cookie.
    SessionRenewed,
    /// Authentication became active while the connection had no session.
    AuthenticationRequired,
}

/// The way the hub tells a connection to close. The first reason wins.
#[derive(Debug, Default)]
pub(crate) struct Control {
    reason: Mutex<Option<ForcedClose>>,
    notify: Notify,
}

impl Control {
    fn close(&self, reason: ForcedClose) {
        lock(&self.reason).get_or_insert(reason);
        // A permit is kept when the connection is not waiting yet: no request is lost.
        self.notify.notify_one();
    }

    /// Resolves when the connection must close, with the reason.
    pub(crate) async fn closed(&self) -> ForcedClose {
        loop {
            if let Some(reason) = *lock(&self.reason) {
                return reason;
            }
            self.notify.notified().await;
        }
    }
}

/// Capacity of the queue of session end events of the hub.
const SESSION_EVENT_QUEUE: usize = 256;

/// The hub. Cloning shares it.
#[derive(Clone)]
pub struct Hub {
    inner: Arc<Inner>,
}

struct Inner {
    limits: WsLimits,
    registry: ChannelRegistry,
    counters: Arc<WsCounters>,
    bus: EventBus<ChannelEvent>,
    /// Taken by [`Hub::start`].
    subscription: Mutex<Option<Subscription<ChannelEvent>>>,
    state: Mutex<State>,
    next_client: AtomicU64,
    shutdown: OnceLock<ShutdownSignal>,
    /// The spectrum channel's routes, once the spectrum service is attached (task 048).
    spectrum: OnceLock<SpectrumRoutes>,
    /// The log channel's routes, once the recent-entries buffer is attached (task 156).
    logs: OnceLock<LogRoutes>,
}

#[derive(Default)]
struct State {
    clients: HashMap<u64, ClientEntry>,
    /// The last event of every state-like channel, sent to a client when it subscribes.
    snapshots: HashMap<Arc<str>, ChannelEvent>,
}

struct ClientEntry {
    queue: Arc<ClientQueue>,
    identity: Identity,
    control: Arc<Control>,
    subscriptions: HashSet<Arc<str>>,
    /// The `binaryId` of the next binary channel the client subscribes to.
    next_binary_id: u16,
}

impl Hub {
    /// A hub that forwards the events of `bus` for the channels of `registry`. It subscribes to
    /// the bus at once, so no event published from now on is missed; forwarding starts with
    /// [`Hub::start`].
    #[must_use]
    pub fn new(bus: EventBus<ChannelEvent>, registry: ChannelRegistry, limits: WsLimits) -> Self {
        let subscription = bus.subscribe(limits.bus_capacity);
        Self {
            inner: Arc::new(Inner {
                limits,
                registry,
                counters: Arc::new(WsCounters::default()),
                bus,
                subscription: Mutex::new(Some(subscription)),
                state: Mutex::new(State::default()),
                next_client: AtomicU64::new(1),
                shutdown: OnceLock::new(),
                spectrum: OnceLock::new(),
                logs: OnceLock::new(),
            }),
        }
    }

    /// Serves the spectrum channel from `service`: the clients that subscribe to it hold a lease
    /// on the tap of their device and receive its frames ([`Hub::start_spectrum`] forwards
    /// them). Without it a subscription is refused as not implemented. Attached once.
    pub fn attach_spectrum(&self, service: Spectrum) {
        let _ = self.inner.spectrum.set(SpectrumRoutes::new(service));
    }

    /// Serves the log channel from the recent-entries buffer of the logging system
    /// ([`Hub::start_logs`] forwards the entries). Without it a subscription is refused as not
    /// implemented. Attached once.
    pub fn attach_logs(&self, buffer: Arc<swr_logging::RecentBuffer>) {
        let _ = self.inner.logs.set(LogRoutes::new(buffer));
    }

    /// Starts forwarding the log entries to the clients, one batch per client at most once per
    /// `interval`, until `shutdown` is triggered. `None` without an attached buffer.
    #[must_use]
    pub fn start_logs(
        &self,
        runtime: &Handle,
        shutdown: &ShutdownSignal,
        interval: Duration,
    ) -> Option<JoinHandle<()>> {
        let routes = self.inner.logs.get()?.clone();
        Some(runtime.spawn(logs::run(routes, shutdown.clone(), interval)))
    }

    /// Starts forwarding the spectrum frames to the clients until `shutdown` is triggered; the
    /// rate of every client follows the treatment `degradation` gives to secondary visuals.
    /// `None` when no spectrum service is attached.
    #[must_use]
    pub fn start_spectrum(
        &self,
        runtime: &Handle,
        shutdown: &ShutdownSignal,
        degradation: DegradationState,
    ) -> Option<JoinHandle<()>> {
        let routes = self.inner.spectrum.get()?.clone();
        let frames = routes.service().subscribe(FRAME_QUEUE);
        let shutdown = shutdown.clone();
        Some(runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => break,
                    delivery = frames.recv() => {
                        let Some(delivery) = delivery else { break };
                        if delivery.dropped > 0 {
                            routes.count_lost(delivery.dropped);
                        }
                        routes.dispatch(
                            &delivery.event,
                            degradation.treatment(Priority::SecondaryVisuals),
                        );
                    }
                }
            }
        }))
    }

    /// The counters of the spectrum channel; `None` without a spectrum service.
    #[must_use]
    pub fn spectrum_stats(&self) -> Option<SpectrumStats> {
        self.inner.spectrum.get().map(SpectrumRoutes::stats)
    }

    /// Clients subscribed to the spectrum channel now.
    #[must_use]
    pub fn spectrum_clients(&self) -> usize {
        self.inner.spectrum.get().map_or(0, SpectrumRoutes::len)
    }

    /// Clients subscribed to `channel` now.
    #[must_use]
    pub fn subscribers(&self, channel: &str) -> usize {
        self.inner
            .lock()
            .clients
            .values()
            .filter(|entry| entry.subscriptions.contains(channel))
            .count()
    }

    /// Starts forwarding events on `runtime` until `shutdown` is triggered. Clients also close
    /// when it triggers. Returns `None` when the hub was started already.
    #[must_use]
    pub fn start(&self, runtime: &Handle, shutdown: &ShutdownSignal) -> Option<JoinHandle<()>> {
        let subscription = lock(&self.inner.subscription).take()?;
        let _ = self.inner.shutdown.set(shutdown.clone());
        let inner = Arc::clone(&self.inner);
        let shutdown = shutdown.clone();
        Some(runtime.spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => break,
                    delivery = subscription.recv() => {
                        let Some(delivery) = delivery else { break };
                        if delivery.dropped > 0 {
                            inner.counters.count_drop(DropReason::BusOverflow, delivery.dropped);
                        }
                        inner.dispatch(&delivery.event);
                    }
                }
            }
        }))
    }

    /// The event bus the hub is subscribed to.
    #[must_use]
    pub fn event_bus(&self) -> &EventBus<ChannelEvent> {
        &self.inner.bus
    }

    /// The limits in force.
    #[must_use]
    pub fn limits(&self) -> &WsLimits {
        &self.inner.limits
    }

    /// The channels offered.
    #[must_use]
    pub fn registry(&self) -> &ChannelRegistry {
        &self.inner.registry
    }

    /// The counters, for monitoring.
    #[must_use]
    pub fn stats(&self) -> WsStats {
        self.inner.counters.snapshot()
    }

    pub(crate) fn counters(&self) -> &Arc<WsCounters> {
        &self.inner.counters
    }

    /// The signal that stops the clients; a signal that never triggers before the hub started.
    pub(crate) fn shutdown_signal(&self) -> ShutdownSignal {
        self.inner.shutdown.get().cloned().unwrap_or_default()
    }

    /// Starts closing the connections whose session ends, until `shutdown` is triggered (task
    /// 120): every session end `auth` publishes closes the connections opened with that session,
    /// and every `session_check_interval` the sessions in memory are checked for expiry (an
    /// expired one is ended and published, which closes its connections) and, once
    /// authentication is active, the connections opened without a session are closed. `None`
    /// without an authentication service.
    #[must_use]
    pub fn start_session_watch(
        &self,
        runtime: &Handle,
        shutdown: &ShutdownSignal,
        auth: Option<swr_auth::Authenticator>,
    ) -> Option<JoinHandle<()>> {
        let auth = auth?;
        // Subscribed now, so no end published from here on is missed.
        let events = auth.session_events().subscribe(SESSION_EVENT_QUEUE);
        let hub = self.clone();
        let shutdown = shutdown.clone();
        let period = self
            .inner
            .limits
            .session_check_interval
            .max(Duration::from_millis(10));
        Some(runtime.spawn(async move {
            let mut check = tokio::time::interval_at(tokio::time::Instant::now() + period, period);
            check.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                tokio::select! {
                    biased;
                    () = shutdown.wait() => break,
                    delivery = events.recv() => {
                        let Some(delivery) = delivery else { break };
                        if delivery.dropped > 0 {
                            // Ends were lost to a full queue: close every connection whose
                            // session is no longer live.
                            hub.close_where(
                                |identity| identity.session_id.is_some_and(|id| !auth.is_live(id)),
                                ForcedClose::SessionEnded,
                            );
                        }
                        let ended = delivery.event;
                        let reason = if ended.cause == swr_auth::EndCause::Renewed {
                            ForcedClose::SessionRenewed
                        } else {
                            ForcedClose::SessionEnded
                        };
                        hub.close_where(
                            |identity| identity.session_id == Some(ended.session_id),
                            reason,
                        );
                    }
                    _ = check.tick() => {
                        if !auth.is_active() {
                            continue;
                        }
                        hub.close_where(
                            |identity| identity.session_id.is_none(),
                            ForcedClose::AuthenticationRequired,
                        );
                        if hub.has_sessions()
                            && let Err(error) = auth.expire_due().await
                        {
                            swr_logging::security!(
                                warn,
                                code = error.code(),
                                "the expiry check of the WebSocket sessions failed"
                            );
                        }
                    }
                }
            }
        }))
    }

    /// Tells every connection whose identity matches to close; returns how many.
    pub(crate) fn close_where(
        &self,
        matches: impl Fn(&Identity) -> bool,
        reason: ForcedClose,
    ) -> usize {
        let state = self.inner.lock();
        let mut count = 0;
        for entry in state
            .clients
            .values()
            .filter(|entry| matches(&entry.identity))
        {
            entry.control.close(reason);
            count += 1;
        }
        count
    }

    fn has_sessions(&self) -> bool {
        self.inner
            .lock()
            .clients
            .values()
            .any(|entry| entry.identity.session_id.is_some())
    }

    /// Admits a connection without an identity (authentication not active, unknown address).
    #[cfg(test)]
    pub(crate) fn admit(&self) -> Result<Client, Refusal> {
        self.admit_as(Identity::default())
    }

    /// Admits a connection if the limits and the state of the application allow it: the total,
    /// the connections of the same user and those from the same address.
    pub(crate) fn admit_as(&self, identity: Identity) -> Result<Client, Refusal> {
        let inner = &self.inner;
        if inner
            .shutdown
            .get()
            .is_some_and(ShutdownSignal::is_triggered)
        {
            inner.counters.refused.fetch_add(1, Ordering::Relaxed);
            return Err(Refusal::ShuttingDown);
        }
        let mut state = inner.lock();
        let of_user = identity.user_id.map_or(0, |user| {
            state
                .clients
                .values()
                .filter(|entry| entry.identity.user_id == Some(user))
                .count()
        });
        let of_address = identity.address.map_or(0, |address| {
            state
                .clients
                .values()
                .filter(|entry| entry.identity.address == Some(address))
                .count()
        });
        let refusal = if state.clients.len() >= inner.limits.max_connections {
            Some(Refusal::ConnectionLimit)
        } else if identity.user_id.is_some() && of_user >= inner.limits.max_connections_per_user {
            Some(Refusal::UserLimit)
        } else if identity.address.is_some()
            && of_address >= inner.limits.max_connections_per_address
        {
            Some(Refusal::AddressLimit)
        } else {
            None
        };
        if let Some(refusal) = refusal {
            drop(state);
            inner.counters.refused.fetch_add(1, Ordering::Relaxed);
            match refusal {
                Refusal::UserLimit => {
                    inner.counters.refused_user.fetch_add(1, Ordering::Relaxed);
                }
                Refusal::AddressLimit => {
                    inner
                        .counters
                        .refused_address
                        .fetch_add(1, Ordering::Relaxed);
                }
                Refusal::ConnectionLimit | Refusal::ShuttingDown => {}
            }
            return Err(refusal);
        }
        let id = inner.next_client.fetch_add(1, Ordering::Relaxed);
        let queue = Arc::new(ClientQueue::new(
            inner.limits.queue_capacity,
            Arc::clone(&inner.counters),
        ));
        let control = Arc::new(Control::default());
        state.clients.insert(
            id,
            ClientEntry {
                queue: Arc::clone(&queue),
                identity,
                control: Arc::clone(&control),
                subscriptions: HashSet::new(),
                next_binary_id: 1,
            },
        );
        drop(state);
        inner.counters.accepted.fetch_add(1, Ordering::Relaxed);
        inner.counters.clients.fetch_add(1, Ordering::Relaxed);
        Ok(Client {
            hub: Arc::clone(inner),
            id,
            queue,
            control,
        })
    }

    /// Waits until every client has gone, at most `timeout`. Returns whether none is left.
    pub async fn wait_idle(&self, timeout: Duration) -> bool {
        let deadline = Instant::now() + timeout;
        loop {
            if lock(&self.inner.state).clients.is_empty() {
                return true;
            }
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

impl Inner {
    fn lock(&self) -> MutexGuard<'_, State> {
        lock(&self.state)
    }

    /// Forwards one event to the clients subscribed to its channel. Pushes only: nothing here
    /// waits for a client.
    fn dispatch(&self, event: &ChannelEvent) {
        let Some(spec) = self.registry.get(event.channel()) else {
            // Nobody can subscribe to a channel that is not registered.
            return;
        };
        let policy = spec.policy();
        let mut state = self.lock();
        if policy == DropPolicy::Latest {
            state
                .snapshots
                .insert(Arc::clone(spec.name()), event.clone());
        }
        for entry in state.clients.values() {
            if entry.subscriptions.contains(event.channel()) {
                entry.queue.push(policy, event.clone());
            }
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// A connected client. Dropping it releases its subscriptions, its queue and its place in the
/// connection limit, whatever the way the connection ended.
pub(crate) struct Client {
    hub: Arc<Inner>,
    id: u64,
    queue: Arc<ClientQueue>,
    control: Arc<Control>,
}

impl Client {
    pub(crate) fn queue(&self) -> &ClientQueue {
        &self.queue
    }

    /// The way the hub tells this connection to close.
    pub(crate) fn control_handle(&self) -> &Arc<Control> {
        &self.control
    }

    /// Subscribes to a channel. A state-like channel sends its last value (the snapshot) first.
    /// The permission a subscription to `channel` needs; `None` for an unknown channel.
    pub(crate) fn channel_permission(&self, channel: &str) -> Option<swr_auth::Permission> {
        self.hub
            .registry
            .get(channel)
            .map(crate::ws::channels::ChannelSpec::permission)
    }

    pub(crate) fn subscribe(&self, channel: &str) -> Result<(), WsError> {
        let hub = &self.hub;
        let spec = hub.registry.get(channel).ok_or(WsError::UnknownChannel)?;
        if spec.is_binary() {
            // A binary channel is subscribed with its parameters ([`Client::subscribe_spectrum`]).
            return Err(WsError::MalformedMessage(vec![FieldProblem::required(
                "params",
            )]));
        }
        let mut state = hub.lock();
        let snapshot = (spec.policy() == DropPolicy::Latest)
            .then(|| state.snapshots.get(channel).cloned())
            .flatten();
        let entry = state
            .clients
            .get_mut(&self.id)
            .ok_or(WsError::NotSubscribed)?;
        if entry.subscriptions.contains(channel) {
            return Err(WsError::AlreadySubscribed);
        }
        if entry.subscriptions.len() >= hub.limits.max_subscriptions {
            return Err(WsError::SubscriptionLimit);
        }
        entry.subscriptions.insert(Arc::clone(spec.name()));
        entry.queue.add_channel(spec.name());
        // Under the lock of the hub, so that no event falls between the snapshot and the first
        // event that follows it.
        if let Some(snapshot) = snapshot {
            entry.queue.push(spec.policy(), snapshot);
        }
        Ok(())
    }

    /// Subscribes to the spectrum channel: takes a lease on the tap of the device (which may wait
    /// for the device's worker, so it runs in the blocking pool), registers the route of the
    /// client and returns the `binaryId` of its frames.
    pub(crate) async fn subscribe_spectrum(
        &self,
        params: Option<&Map<String, Value>>,
    ) -> Result<u16, WsError> {
        let hub = &self.hub;
        let routes = hub.spectrum.get().ok_or_else(|| {
            WsError::refused(&swr_core::Error::from(
                crate::error::ApiError::NotImplemented,
            ))
        })?;
        let spec = hub
            .registry
            .get(SPECTRUM_CHANNEL)
            .ok_or(WsError::UnknownChannel)?;
        {
            let state = hub.lock();
            let entry = state.clients.get(&self.id).ok_or(WsError::NotSubscribed)?;
            if entry.subscriptions.contains(SPECTRUM_CHANNEL) {
                return Err(WsError::AlreadySubscribed);
            }
            if entry.subscriptions.len() >= hub.limits.max_subscriptions {
                return Err(WsError::SubscriptionLimit);
            }
        }
        let params = parse_params(params)?;
        let limits = routes.service().limits();
        if let Some(fps) = params.max_fps
            && fps > limits.max_frames_per_second
        {
            return Err(WsError::refused(&swr_core::Error::from(
                swr_dsp::DspError::FftRateNotAllowed {
                    frames_per_second: fps,
                    max: limits.max_frames_per_second,
                },
            )));
        }
        let service = routes.service().clone();
        let device = params.device.clone();
        let lease = tokio::task::spawn_blocking(move || service.acquire(&device))
            .await
            .map_err(|_| {
                WsError::refused(&swr_core::Error::from(crate::error::ApiError::Internal))
            })?
            .map_err(refusal)?;
        let mut state = hub.lock();
        let entry = state
            .clients
            .get_mut(&self.id)
            .ok_or(WsError::NotSubscribed)?;
        if entry.subscriptions.contains(SPECTRUM_CHANNEL) {
            return Err(WsError::AlreadySubscribed);
        }
        let binary_id = entry.next_binary_id;
        entry.next_binary_id = entry.next_binary_id.wrapping_add(1).max(1);
        entry.subscriptions.insert(Arc::clone(spec.name()));
        entry.queue.add_binary_channel(spec.name(), binary_id);
        routes.add(
            self.id,
            Route::new(
                Arc::clone(&entry.queue),
                Arc::clone(spec.name()),
                &params,
                lease,
            ),
        );
        Ok(binary_id)
    }

    /// Subscribes to the log channel with the filter its parameters describe. The `Security`
    /// category is left out when `hide_security` (the subject lacks `logs.security`).
    pub(crate) fn subscribe_logs(
        &self,
        params: Option<&Map<String, Value>>,
        hide_security: bool,
    ) -> Result<(), WsError> {
        let hub = &self.hub;
        let routes = hub.logs.get().ok_or_else(|| {
            WsError::refused(&swr_core::Error::from(
                crate::error::ApiError::NotImplemented,
            ))
        })?;
        let spec = hub
            .registry
            .get(LOGS_CHANNEL)
            .ok_or(WsError::UnknownChannel)?;
        let filter = logs::parse_params(params, hide_security)?;
        let mut state = hub.lock();
        let entry = state
            .clients
            .get_mut(&self.id)
            .ok_or(WsError::NotSubscribed)?;
        if entry.subscriptions.contains(LOGS_CHANNEL) {
            return Err(WsError::AlreadySubscribed);
        }
        if entry.subscriptions.len() >= hub.limits.max_subscriptions {
            return Err(WsError::SubscriptionLimit);
        }
        entry.subscriptions.insert(Arc::clone(spec.name()));
        entry.queue.add_channel(spec.name());
        routes.add(
            self.id,
            Arc::clone(&entry.queue),
            Arc::clone(spec.name()),
            &filter,
        );
        Ok(())
    }

    /// Unsubscribes from a channel; what was queued for it is discarded.
    pub(crate) fn unsubscribe(&self, channel: &str) -> Result<(), WsError> {
        let mut state = self.hub.lock();
        let entry = state
            .clients
            .get_mut(&self.id)
            .ok_or(WsError::NotSubscribed)?;
        if !entry.subscriptions.remove(channel) {
            return Err(WsError::NotSubscribed);
        }
        entry.queue.remove_channel(channel);
        drop(state);
        if channel == SPECTRUM_CHANNEL
            && let Some(routes) = self.hub.spectrum.get()
        {
            routes.remove(self.id);
        }
        if channel == LOGS_CHANNEL
            && let Some(routes) = self.hub.logs.get()
        {
            routes.remove(self.id);
        }
        Ok(())
    }

    #[cfg(test)]
    pub(crate) fn subscription_count(&self) -> usize {
        self.hub
            .lock()
            .clients
            .get(&self.id)
            .map_or(0, |entry| entry.subscriptions.len())
    }
}

impl Drop for Client {
    fn drop(&mut self) {
        // The entry owns the subscriptions; removing it releases them and the queue. The route of
        // the spectrum channel, with its lease on the tap, goes with it.
        let removed = self.hub.lock().clients.remove(&self.id).is_some();
        if let Some(routes) = self.hub.spectrum.get() {
            routes.remove(self.id);
        }
        if let Some(routes) = self.hub.logs.get() {
            routes.remove(self.id);
        }
        if removed {
            self.hub.counters.clients.fetch_sub(1, Ordering::Relaxed);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::SystemTime;

    fn hub_with(limits: WsLimits) -> (Hub, EventBus<ChannelEvent>) {
        let bus = EventBus::new();
        let registry = ChannelRegistry::standard().with_channel(
            "test.log",
            DropPolicy::DropOldest,
            swr_auth::Permission::LogsView,
        );
        (Hub::new(bus.clone(), registry, limits), bus)
    }

    fn status(data: &str) -> ChannelEvent {
        ChannelEvent::new("system.status", SystemTime::UNIX_EPOCH, data)
    }

    fn started(hub: &Hub) -> (ShutdownSignal, JoinHandle<()>) {
        let shutdown = ShutdownSignal::new();
        let handle = hub.start(&Handle::current(), &shutdown).unwrap();
        (shutdown, handle)
    }

    async fn settle() {
        tokio::time::sleep(Duration::from_millis(50)).await;
    }

    #[tokio::test]
    async fn a_subscribed_client_receives_the_events_of_its_channel_only() {
        let (hub, bus) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        let client = hub.admit().unwrap();
        client.subscribe("system.status").unwrap();
        bus.publish(status("1"));
        bus.publish(ChannelEvent::new("test.log", SystemTime::UNIX_EPOCH, "log"));
        settle().await;
        let first = client.queue().pop().unwrap();
        assert_eq!(first.event.data(), "1");
        assert!(client.queue().pop().is_none());
        shutdown.trigger();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn a_new_subscriber_first_receives_the_snapshot_of_a_state_channel() {
        let (hub, bus) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        bus.publish(status("old"));
        bus.publish(status("current"));
        settle().await;
        let client = hub.admit().unwrap();
        client.subscribe("system.status").unwrap();
        let snapshot = client.queue().pop().unwrap();
        assert_eq!(snapshot.event.data(), "current");
        assert_eq!((snapshot.seq, snapshot.dropped), (1, 0));
        bus.publish(status("next"));
        settle().await;
        assert_eq!(client.queue().pop().unwrap().event.data(), "next");
        shutdown.trigger();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn stream_channels_have_no_snapshot() {
        let (hub, bus) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        bus.publish(ChannelEvent::new(
            "test.log",
            SystemTime::UNIX_EPOCH,
            "past",
        ));
        settle().await;
        let client = hub.admit().unwrap();
        client.subscribe("test.log").unwrap();
        assert!(client.queue().pop().is_none());
        shutdown.trigger();
        task.await.unwrap();
    }

    #[test]
    fn subscription_rules() {
        let (hub, _) = hub_with(WsLimits {
            max_subscriptions: 1,
            ..WsLimits::default()
        });
        let client = hub.admit().unwrap();
        assert_eq!(client.subscribe("no.such"), Err(WsError::UnknownChannel));
        assert_eq!(
            client.unsubscribe("system.status"),
            Err(WsError::NotSubscribed)
        );
        client.subscribe("system.status").unwrap();
        assert_eq!(
            client.subscribe("system.status"),
            Err(WsError::AlreadySubscribed)
        );
        assert_eq!(
            client.subscribe("test.log"),
            Err(WsError::SubscriptionLimit)
        );
        client.unsubscribe("system.status").unwrap();
        client.subscribe("test.log").unwrap();
        assert_eq!(client.subscription_count(), 1);
    }

    #[test]
    fn the_connection_limit_is_enforced_and_a_place_frees_when_a_client_drops() {
        let (hub, _) = hub_with(WsLimits {
            max_connections: 2,
            ..WsLimits::default()
        });
        let first = hub.admit().unwrap();
        let _second = hub.admit().unwrap();
        assert_eq!(hub.admit().err(), Some(Refusal::ConnectionLimit));
        assert_eq!(hub.stats().clients_connected, 2);
        assert_eq!(hub.stats().connections_refused, 1);
        drop(first);
        assert_eq!(hub.stats().clients_connected, 1);
        assert!(hub.admit().is_ok());
        assert_eq!(hub.stats().connections_accepted, 3);
    }

    #[tokio::test]
    async fn dropping_a_client_releases_its_subscriptions_and_queue() {
        let (hub, bus) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        let client = hub.admit().unwrap();
        client.subscribe("system.status").unwrap();
        let queue = Arc::downgrade(&client.queue);
        assert!(queue.upgrade().is_some());
        drop(client);
        bus.publish(status("x"));
        settle().await;
        assert!(queue.upgrade().is_none());
        assert!(hub.wait_idle(Duration::from_millis(100)).await);
        shutdown.trigger();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn a_slow_client_does_not_change_what_another_receives() {
        let (hub, bus) = hub_with(WsLimits {
            queue_capacity: 4,
            ..WsLimits::default()
        });
        let (shutdown, task) = started(&hub);
        let slow = hub.admit().unwrap();
        let fast = hub.admit().unwrap();
        slow.subscribe("test.log").unwrap();
        fast.subscribe("test.log").unwrap();
        let mut seen = Vec::new();
        for value in 0..100 {
            bus.publish(ChannelEvent::new(
                "test.log",
                SystemTime::UNIX_EPOCH,
                value.to_string(),
            ));
            settle_short().await;
            while let Some(out) = fast.queue().pop() {
                seen.push(out.event.data().to_owned());
            }
        }
        assert_eq!(seen, (0..100).map(|v| v.to_string()).collect::<Vec<_>>());
        assert_eq!(slow.queue().len(), 4);
        assert_eq!(hub.stats().dropped_queue_full, 96);
        shutdown.trigger();
        task.await.unwrap();
    }

    async fn settle_short() {
        tokio::time::sleep(Duration::from_millis(3)).await;
    }

    #[tokio::test]
    async fn events_for_unregistered_channels_are_ignored() {
        let (hub, bus) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        let client = hub.admit().unwrap();
        client.subscribe("system.status").unwrap();
        bus.publish(ChannelEvent::new(
            "other.thing",
            SystemTime::UNIX_EPOCH,
            "x",
        ));
        settle().await;
        assert!(client.queue().pop().is_none());
        shutdown.trigger();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn a_hub_that_falls_behind_the_bus_counts_the_loss() {
        let (hub, bus) = hub_with(WsLimits {
            bus_capacity: 2,
            ..WsLimits::default()
        });
        // Published before the hub runs: only the newest two fit.
        for value in 0..10 {
            bus.publish(status(&value.to_string()));
        }
        let (shutdown, task) = started(&hub);
        settle().await;
        assert_eq!(hub.stats().dropped_bus_overflow, 8);
        let client = hub.admit().unwrap();
        client.subscribe("system.status").unwrap();
        assert_eq!(client.queue().pop().unwrap().event.data(), "9");
        shutdown.trigger();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn no_connection_is_admitted_once_the_application_stops() {
        let (hub, _) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        shutdown.trigger();
        task.await.unwrap();
        assert_eq!(hub.admit().err(), Some(Refusal::ShuttingDown));
    }

    #[tokio::test]
    async fn the_hub_starts_once() {
        let (hub, _) = hub_with(WsLimits::default());
        let (shutdown, task) = started(&hub);
        assert!(hub.start(&Handle::current(), &shutdown).is_none());
        shutdown.trigger();
        task.await.unwrap();
    }

    #[tokio::test]
    async fn waiting_for_idle_times_out_while_a_client_remains() {
        let (hub, _) = hub_with(WsLimits::default());
        let client = hub.admit().unwrap();
        assert!(!hub.wait_idle(Duration::from_millis(30)).await);
        drop(client);
        assert!(hub.wait_idle(Duration::from_millis(30)).await);
    }

    #[test]
    fn a_subscription_needs_the_permission_of_its_channel() {
        use crate::ws::connection::WsSubject;
        use swr_auth::Role;
        let (hub, _bus) = hub_with(WsLimits::default());
        let client = hub.admit().unwrap();
        let viewer = WsSubject {
            granted: Role::Viewer.permissions(),
            user: Some("viewer".to_owned()),
        };
        assert_eq!(viewer.check(&client, "system.status"), Ok(()));
        let refused = viewer.check(&client, "animation.export").unwrap_err();
        assert_eq!(refused.code(), "auth.forbidden");
        assert_eq!(refused.class(), swr_core::ErrorClass::NotPermitted);
        assert_eq!(
            viewer.check(&client, "test.log").unwrap_err().code(),
            "auth.forbidden"
        );
        // An unknown channel is left to the subscription, which answers `unknown_channel`.
        assert_eq!(viewer.check(&client, "no.channel"), Ok(()));
        let operator = WsSubject {
            granted: Role::Operator.permissions(),
            user: None,
        };
        assert_eq!(operator.check(&client, "animation.export"), Ok(()));
        assert_eq!(operator.check(&client, "test.log"), Ok(()));
    }

    #[test]
    fn every_standard_channel_declares_a_permission() {
        for channel in ChannelRegistry::standard().channels() {
            let permission = channel.permission();
            assert!(
                swr_auth::Permission::ALL.contains(&permission),
                "{}",
                channel.name()
            );
        }
    }
}
