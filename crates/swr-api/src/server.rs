// SPDX-License-Identifier: GPL-3.0-or-later

//! The HTTP server as a service of the composition root: binds the address, serves the router,
//! stops gracefully.

use std::io::ErrorKind;
use std::net::SocketAddr;

use axum::Router;
use swr_core::{Service, ServiceError, ShutdownSignal};
use tokio::net::TcpListener;
use tokio::runtime::Handle;
use tokio::task::JoinHandle;

use crate::access::ListenPlan;
use crate::router;
use crate::system::ApiContext;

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

    fn router(&self) -> Router {
        #[cfg(test)]
        let extra = (self.extra)();
        #[cfg(not(test))]
        let extra = crate::authorization::Routes::new();
        router::build(self.context.clone(), extra)
    }
}

impl Service for ApiServer {
    fn name(&self) -> &'static str {
        "swr-api"
    }

    fn start(&mut self, shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        if self.running.is_some() {
            return Err(ServiceError::new("the Web API is already started"));
        }
        let runtime = Handle::try_current()
            .map_err(|_| ServiceError::new("the Web API must start inside the runtime"))?;
        let address = self.plan.address();
        let std_listener = bind(address)?;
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
        let service = self
            .router()
            .into_make_service_with_connect_info::<SocketAddr>();
        let server = axum::serve(tcp, service)
            .with_graceful_shutdown(async move { waiter.wait().await });
        let task = runtime.spawn(async move {
            if let Err(error) = server.await {
                swr_logging::network!(error, %error, "the HTTP server stopped with an error");
            }
        });
        // The hub forwards the bus to the clients; the publisher feeds `system.status`. Both end
        // when the shutdown signal triggers, and so do the clients.
        let mut background = Vec::new();
        background.extend(self.context.hub().start(&runtime, &shutdown));
        // The spectrum frames of the clients' devices, at the rate the load allows.
        background.extend(self.context.hub().start_spectrum(
            &runtime,
            &shutdown,
            self.context.monitor().degradation_state(),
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
        background.push(runtime.spawn(crate::pipelines::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::receptions::publish(
            self.context.clone(),
            shutdown.clone(),
        )));
        background.push(runtime.spawn(crate::products::publish(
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
            "listening"
        );
        self.running = Some(Running {
            runtime,
            task,
            background,
            shutdown,
            local_addr,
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
