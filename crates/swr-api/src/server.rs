// SPDX-License-Identifier: GPL-3.0-or-later

//! The HTTP server as a service of the composition root: binds the address, serves the router,
//! stops gracefully.

use std::io::ErrorKind;
use std::net::SocketAddr;

use axum::Router;
use swr_config::HttpsMode;
use swr_core::{Service, ServiceError, ShutdownSignal};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::access::ListenPlan;
use crate::redirect;
use crate::router;
use crate::system::ApiContext;
use crate::tls::{Tls, TlsListener};

/// The Web API as a service.
///
/// `start` must run inside the asynchronous runtime (it spawns the server on it); `stop` must
/// run on a thread that is not a runtime thread, as the composition root does.
pub struct ApiServer {
    plan: ListenPlan,
    context: ApiContext,
    #[cfg(test)]
    extra: fn() -> crate::authorization::Routes,
    running: Option<Running>,
}

struct Running {
    runtime: Handle,
    task: JoinHandle<()>,
    /// The hub's forwarding task and the publisher of `system.status`.
    background: Vec<JoinHandle<()>>,
    shutdown: ShutdownSignal,
    local_addr: SocketAddr,
    redirect_addr: Option<SocketAddr>,
    phone_addr: Option<SocketAddr>,
}

impl ApiServer {
    /// A server that listens as `plan` says and answers with `context`.
    #[must_use]
    pub fn new(plan: ListenPlan, context: ApiContext) -> Self {
        Self {
            plan,
            context,
            #[cfg(test)]
            extra: crate::authorization::Routes::new,
            running: None,
        }
    }

    /// Adds routes under the same layers as the API (tests).
    #[cfg(test)]
    pub(crate) fn with_routes(mut self, routes: fn() -> crate::authorization::Routes) -> Self {
        self.extra = routes;
        self
    }

    /// The address the server is bound to; `None` before it started.
    #[must_use]
    pub fn local_addr(&self) -> Option<SocketAddr> {
        self.running.as_ref().map(|running| running.local_addr)
    }

    /// The address of the plain HTTP listener that redirects to HTTPS, when there is one.
    #[must_use]
    pub fn redirect_addr(&self) -> Option<SocketAddr> {
        self.running
            .as_ref()
            .and_then(|running| running.redirect_addr)
    }

    /// The HTTPS address for a phone, when there is one.
    #[must_use]
    pub fn phone_addr(&self) -> Option<SocketAddr> {
        self.running.as_ref().and_then(|running| running.phone_addr)
    }

    /// Opens the HTTPS address for a phone. Without it the station works as before: a port that is
    /// taken is said in the log and does not stop the start.
    fn bind_phone(&self, runtime: &Handle) -> Option<(TcpListener, SocketAddr, Tls)> {
        let tls = self.plan.phone_tls()?.clone();
        let address = SocketAddr::new(self.plan.address().ip(), self.plan.phone_port()?);
        let _enter = runtime.enter();
        let opened = bind(address).and_then(|listener| {
            let failed = |e| ServiceError::new(format!("cannot listen on {address}: {e}"));
            let bound = listener.local_addr().map_err(failed)?;
            Ok((TcpListener::from_std(listener).map_err(failed)?, bound))
        });
        match opened {
            Ok((listener, bound)) => Some((listener, bound, tls)),
            Err(error) => {
                swr_logging::network!(
                    warn,
                    %error,
                    "no HTTPS address for a phone: the compass of a phone does not work"
                );
                None
            }
        }
    }

    fn router(&self, for_phone: Option<Tls>) -> Router {
        #[cfg(test)]
        let extra = (self.extra)();
        #[cfg(not(test))]
        let extra = crate::authorization::Routes::new();
        let context = self.context.clone();
        router::build(
            match for_phone {
                Some(tls) => context.for_phone(tls),
                None => context,
            },
            extra,
        )
    }
}

impl Service for ApiServer {
    fn name(&self) -> &'static str {
        "swr-api"
    }

    #[allow(clippy::too_many_lines)] // One linear sequence; splitting it would scatter the steps.
    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.running.is_some() {
            return Err(ServiceError::new("the Web API is already started"));
        }
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the Web API must start inside the runtime"))?;
        let address = self.plan.address();
        // HTTPS that is asked for and cannot be served is an error, never plain HTTP.
        let tls = match self.plan.https() {
            HttpsMode::Off => None,
            _ => Some(self.plan.tls().cloned().ok_or_else(|| {
                ServiceError::new("HTTPS is configured but its certificate was not prepared")
            })?),
        };
        let std_listener = bind(address)?;
        // Bound before anything is spawned: a port that is taken fails the start as a whole.
        let redirect_listener = match (&tls, self.plan.redirect_port()) {
            (Some(_), Some(port)) => {
                let redirect_address = SocketAddr::new(address.ip(), port);
                let listener = bind(redirect_address)?;
                let _enter = runtime.enter();
                Some(TcpListener::from_std(listener).map_err(|e| {
                    ServiceError::new(format!("cannot listen on {redirect_address}: {e}"))
                })?)
            }
            _ => None,
        };
        let local_addr = std_listener
            .local_addr()
            .map_err(|e| ServiceError::new(format!("cannot read the listening address: {e}")))?;
        let tcp = {
            let _enter = runtime.enter();
            TcpListener::from_std(std_listener)
                .map_err(|e| ServiceError::new(format!("cannot listen on {address}: {e}")))?
        };
        let waiter = shutdown.clone();
        // The client address reaches the handlers (security log of the sign-in, task 116).
        let phone = self.bind_phone(&runtime);
        if let Some((_, address, _)) = &phone {
            self.context = self.context.clone().with_phone_port(address.port());
        }
        let router = self.router(None);
        let limits = crate::connections::ConnectionLimits::from(self.context.limits());
        let task = if let Some(tls) = &tls {
            let listener = TlsListener::start(tcp, tls, shutdown.clone(), &runtime)
                .map_err(|e| ServiceError::new(format!("cannot listen on {address}: {e}")))?;
            runtime.spawn(crate::connections::serve(
                listener, router, limits, waiter, "https",
            ))
        } else {
            runtime.spawn(crate::connections::serve(
                tcp, router, limits, waiter, "http",
            ))
        };
        // The hub forwards the bus to the clients; the publisher feeds `system.status`. Both end
        // when the shutdown signal triggers, and so do the clients.
        let mut background = Vec::new();
        // The plain HTTP listener that sends every request to HTTPS.
        let redirect_addr = redirect_listener
            .as_ref()
            .and_then(|listener| listener.local_addr().ok());
        if let Some(redirect_listener) = redirect_listener {
            let router = redirect::router(self.plan.access().clone(), local_addr.port());
            let waiter = shutdown.clone();
            background.push(runtime.spawn(async move {
                crate::connections::serve(redirect_listener, router, limits, waiter, "redirect")
                    .await;
            }));
        }
        // The HTTPS address for a phone: the same interface and API, another transport.
        let mut phone_addr = None;
        if let Some((listener, address, tls)) = phone {
            let router = self.router(Some(tls.clone()));
            let waiter = shutdown.clone();
            match TlsListener::start(listener, &tls, shutdown.clone(), &runtime) {
                Ok(listener) => {
                    phone_addr = Some(address);
                    background.push(runtime.spawn(async move {
                        crate::connections::serve(listener, router, limits, waiter, "phone").await;
                    }));
                }
                Err(error) => swr_logging::network!(
                    warn,
                    %error,
                    "no HTTPS address for a phone: the compass of a phone does not work"
                ),
            }
        }
        background.extend(self.context.hub().start(&runtime, &shutdown));
        // The connections whose session ends are closed (task 120).
        background.extend(self.context.hub().start_session_watch(
            &runtime,
            &shutdown,
            self.context.auth().cloned(),
        ));
        // The spectrum frames of the clients' devices, at the rate the load allows.
        background.extend(self.context.hub().start_spectrum(
            &runtime,
            &shutdown,
            self.context.monitor().degradation_state(),
        ));
        // The log entries, filtered for each client, at most once per interface update interval.
        background.extend(self.context.hub().start_logs(
            &runtime,
            &shutdown,
            self.context.interface_update_interval(),
        ));
        background.push(runtime.spawn(crate::ws::publish_system_status(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::ws::publish_monitor(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::ws::publish_constellation(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::chain::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::pipelines::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::receptions::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::alerts::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::products::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::external::publish_events(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::animations::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::sdr::publish(self.context.clone(), shutdown.clone())));
        background.push(runtime.spawn(crate::sdr::publish_status(
            self.context.clone(),
            shutdown.clone(),
        )));
        swr_logging::network!(
            info,
            address = %local_addr,
            remote = self.plan.remote(),
            https = self.plan.https().name(),
            proxies = !self.plan.access().trusted_proxies().is_empty(),
            "listening"
        );
        if let Some(tls) = &tls {
            let info = tls.info();
            swr_logging::network!(
                info,
                certificate = info.fingerprint_sha256.as_str(),
                authority = info
                    .authority_fingerprint_sha256
                    .as_deref()
                    .unwrap_or("none"),
                names = info.names.join(", ").as_str(),
                "HTTPS certificate (SHA-256 fingerprints)"
            );
        }
        if let Some(address) = redirect_addr {
            swr_logging::network!(info, %address, "redirecting plain HTTP to HTTPS");
        }
        if let Some((address, tls)) = phone_addr.zip(self.plan.phone_tls()) {
            swr_logging::network!(
                info,
                %address,
                certificate = tls.info().fingerprint_sha256.as_str(),
                "HTTPS address for a phone"
            );
        }
        self.running = Some(Running {
            runtime,
            task,
            background,
            shutdown,
            local_addr,
            redirect_addr,
            phone_addr,
        });
        Ok(())
    }

    fn stop(&mut self) {
        let Some(Running {
            runtime,
            task,
            background,
            shutdown,
            ..
        }) = self.running.take()
        else {
            return;
        };
        shutdown.trigger();
        // Requests in flight finish; the composition root bounds the wait.
        let hub = self.context.hub().clone();
        let timeout = hub.limits().shutdown_timeout;
        runtime.block_on(async {
            let _ = task.await;
            for task in background {
                let _ = task.await;
            }
            // The WebSocket clients get their close frame (1001) from their own tasks; they are
            // not tracked by the HTTP server once upgraded, so wait for them here.
            if !hub.wait_idle(timeout).await {
                swr_logging::network!(
                    warn,
                    "WebSocket clients did not close in time; the connections are dropped"
                );
            }
        });
        swr_logging::network!(info, "stopped listening");
    }
}

fn bind(address: SocketAddr) -> Result<std::net::TcpListener, ServiceError> {
    let listener = std::net::TcpListener::bind(address).map_err(|error| {
        ServiceError::new(match error.kind() {
            ErrorKind::AddrInUse => format!(
                "port {} on {} is already in use by another program",
                address.port(),
                address.ip()
            ),
            ErrorKind::AddrNotAvailable => format!(
                "the address {} is not available on this computer",
                address.ip()
            ),
            ErrorKind::PermissionDenied => {
                format!("no permission to listen on port {}", address.port())
            }
            _ => format!("cannot listen on {address}: {error}"),
        })
    })?;
    listener
        .set_nonblocking(true)
        .map_err(|e| ServiceError::new(format!("cannot listen on {address}: {e}")))?;
    Ok(listener)
}
