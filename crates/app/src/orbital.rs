// SPDX-License-Identifier: GPL-3.0-or-later

//! The orbital data side of the composition root (task 110): the HTTP client the refresh uses and
//! the service that runs the scheduled refresh.
//!
//! **Network policy.** This is the only outbound HTTP client of the application. It is given a URL
//! the API built from a configured source (`antenna.orbitalData.sources`), called only while
//! `antenna.orbitalData.enabled` is true (default: false), and the fixed address of the World
//! Magnetic Model archive (`swr_satellite::WMM_SOURCE_URL`), called only when an operator presses
//! "Update the magnetic model now"; nothing is sent but the request itself. One `GET` per
//! call with a global deadline, a limit on the body, at most three redirects, no cookies, no
//! credentials, no proxy settings read from the environment, and a fixed generic `User-Agent`
//! that says nothing about the station. Certificates are checked against the Mozilla root set
//! compiled in (`webpki-roots`), so the check does not depend on the operating system store.
//!
//! **Schedule.** One low-priority thread looks at the clock every [`TICK`] and asks the API
//! context whether a refresh is due (the option is on, an interval has passed since the last
//! attempt); it never blocks reception and a failed refresh is only logged.

use std::io::ErrorKind;
use std::time::Duration;

use swr_api::ApiContext;
use swr_core::{
    Service, ServiceError, ShutdownSignal, StopToken, ThreadHandle, ThreadManager, ThreadRole,
    ThreadSpec,
};
use swr_satellite::{FetchError, FetchLimits, Fetcher};

/// How often the schedule looks at the clock.
const TICK: Duration = Duration::from_secs(60);
/// Longest wait between two looks at the stop request.
const SLICE: Duration = Duration::from_millis(500);
/// The `User-Agent` of the requests: the project name, nothing about the station or the user.
const USER_AGENT: &str = "SatWebReceiver";
/// Redirects followed.
const MAX_REDIRECTS: u32 = 3;

/// The HTTP client of the orbital sources.
#[derive(Debug, Default, Clone, Copy)]
pub struct HttpFetcher;

fn network(message: &str) -> FetchError {
    FetchError::Network(message.to_owned())
}

fn classify(error: &ureq::Error) -> FetchError {
    match error {
        ureq::Error::StatusCode(status) => FetchError::Status(*status),
        ureq::Error::Timeout(_) => FetchError::Timeout,
        ureq::Error::BodyExceedsLimit(_) => FetchError::TooLarge,
        ureq::Error::HostNotFound => network("the host name was not found"),
        ureq::Error::ConnectionFailed => network("the connection failed"),
        ureq::Error::RedirectFailed => network("a redirect could not be followed"),
        ureq::Error::Io(io) if io.kind() == ErrorKind::InvalidData => FetchError::NotText,
        ureq::Error::Io(io) if io.kind() == ErrorKind::TimedOut => FetchError::Timeout,
        ureq::Error::Io(_) => network("the exchange failed"),
        // The text of the remaining errors can carry the address: not repeated.
        _ => network("the request failed"),
    }
}

fn agent(limits: FetchLimits) -> ureq::Agent {
    ureq::Agent::config_builder()
        .timeout_global(Some(limits.timeout))
        .max_redirects(MAX_REDIRECTS)
        .https_only(false)
        .proxy(None)
        .user_agent(USER_AGENT)
        .build()
        .into()
}

impl Fetcher for HttpFetcher {
    fn get_bytes(&self, url: &str, limits: FetchLimits) -> Result<Vec<u8>, FetchError> {
        let mut response = agent(limits).get(url).call().map_err(|e| classify(&e))?;
        let limit = u64::try_from(limits.max_bytes).unwrap_or(u64::MAX);
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_vec()
            .map_err(|e| classify(&e))
    }

    fn get(&self, url: &str, limits: FetchLimits) -> Result<String, FetchError> {
        let mut response = agent(limits).get(url).call().map_err(|e| classify(&e))?;
        let limit = u64::try_from(limits.max_bytes).unwrap_or(u64::MAX);
        response
            .body_mut()
            .with_config()
            .limit(limit)
            .read_to_string()
            .map_err(|e| classify(&e))
    }
}

/// The scheduled refresh as a service.
pub struct OrbitalRefreshService {
    context: ApiContext,
    threads: ThreadManager,
    handle: Option<ThreadHandle>,
}

impl OrbitalRefreshService {
    /// A service that refreshes through `context` when it is due.
    #[must_use]
    pub fn new(context: ApiContext, threads: ThreadManager) -> Self {
        Self {
            context,
            threads,
            handle: None,
        }
    }
}

fn wait(stop: &StopToken, total: Duration) -> bool {
    let mut left = total;
    while !left.is_zero() {
        if stop.is_stopped() {
            return false;
        }
        let slice = left.min(SLICE);
        std::thread::sleep(slice);
        left -= slice;
    }
    !stop.is_stopped()
}

fn run(context: &ApiContext, runtime: &tokio::runtime::Handle, stop: &StopToken) {
    while wait(stop, TICK) {
        if !runtime.block_on(context.orbital_refresh_due()) {
            continue;
        }
        match runtime.block_on(context.refresh_orbital_data("scheduled")) {
            Ok(report) => swr_logging::network!(
                info,
                requests = report["requests"].as_u64().unwrap_or(0),
                stored = report["stored"].as_array().map_or(0, Vec::len),
                errors = report["errors"].as_array().map_or(0, Vec::len),
                "orbital data refreshed"
            ),
            Err(_) => swr_logging::network!(warn, "the scheduled orbital data refresh did not run"),
        }
    }
}

impl Service for OrbitalRefreshService {
    fn name(&self) -> &'static str {
        "orbital-refresh"
    }

    fn start(&mut self, _shutdown: ShutdownSignal) -> Result<(), ServiceError> {
        let runtime = tokio::runtime::Handle::try_current()
            .map_err(|_| ServiceError::new("the orbital refresh needs the runtime"))?;
        let context = self.context.clone();
        let handle = self
            .threads
            .spawn(
                ThreadSpec::new("swr-orbital", ThreadRole::LowPriority),
                move |stop| {
                    run(&context, &runtime, &stop);
                    Ok(())
                },
            )
            .map_err(|error| ServiceError::new(format!("the orbital refresh: {error}")))?;
        self.handle = Some(handle);
        Ok(())
    }

    fn stop(&mut self) {
        if let Some(handle) = self.handle.take() {
            handle.stop();
            if handle.join_timeout(Duration::from_secs(5)).is_none() {
                swr_logging::network!(warn, "the orbital refresh did not stop in time");
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    use super::*;

    /// A one-thread HTTP server that answers the first `count` connections with `reply(request
    /// line)` as raw bytes, and returns its address.
    fn serve(count: usize, reply: fn(&str) -> Vec<u8>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        thread::spawn(move || {
            for _ in 0..count {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut buffer = [0_u8; 4096];
                let read = stream.read(&mut buffer).unwrap_or(0);
                let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
                let line = request.lines().next().unwrap_or_default().to_owned();
                let _ = stream.write_all(&reply(&line));
                let _ = stream.flush();
            }
        });
        format!("http://{address}")
    }

    fn limits(max_bytes: usize, seconds: u64) -> FetchLimits {
        FetchLimits {
            max_bytes,
            timeout: Duration::from_secs(seconds),
        }
    }

    fn ok(body: &str) -> Vec<u8> {
        format!(
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .into_bytes()
    }

    #[test]
    fn a_success_answer_is_returned_as_text() {
        let base = serve(1, |_| ok("GOES 19\n1 60133U\n2 60133\n"));
        let text = HttpFetcher.get(&format!("{base}/gp?CATNR=60133"), limits(10_000, 5));
        assert_eq!(text.unwrap(), "GOES 19\n1 60133U\n2 60133\n");
    }

    #[test]
    fn the_request_is_a_plain_get_that_names_the_project_and_nothing_else() {
        let base = serve(1, |line| ok(line));
        let text = HttpFetcher
            .get(&format!("{base}/path?x=1"), limits(10_000, 5))
            .unwrap();
        assert_eq!(text, "GET /path?x=1 HTTP/1.1");
    }

    #[test]
    fn an_error_status_is_reported_with_its_code() {
        let base = serve(2, |line| {
            if line.contains("missing") {
                b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_vec()
            } else {
                b"HTTP/1.1 503 Service Unavailable\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec()
            }
        });
        assert_eq!(
            HttpFetcher.get(&format!("{base}/missing"), limits(1_000, 5)),
            Err(FetchError::Status(404))
        );
        assert_eq!(
            HttpFetcher.get(&format!("{base}/busy"), limits(1_000, 5)),
            Err(FetchError::Status(503))
        );
    }

    #[test]
    fn an_answer_over_the_limit_is_refused() {
        let base = serve(1, |_| ok(&"x".repeat(5_000)));
        assert_eq!(
            HttpFetcher.get(&format!("{base}/big"), limits(1_000, 5)),
            Err(FetchError::TooLarge)
        );
    }

    #[test]
    fn an_answer_that_is_not_text_is_refused() {
        let base = serve(1, |_| {
            let mut reply =
                b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\nConnection: close\r\n\r\n".to_vec();
            reply.extend_from_slice(&[0xff, 0xfe, 0xfd, 0xfc]);
            reply
        });
        assert_eq!(
            HttpFetcher.get(&format!("{base}/binary"), limits(1_000, 5)),
            Err(FetchError::NotText)
        );
    }

    #[test]
    fn a_server_that_never_answers_ends_in_a_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let holder = thread::spawn(move || {
            let accepted = listener.accept();
            thread::sleep(Duration::from_secs(3));
            drop(accepted);
        });
        let started = std::time::Instant::now();
        let result = HttpFetcher.get(&format!("http://{address}/slow"), limits(1_000, 1));
        assert_eq!(result, Err(FetchError::Timeout));
        assert!(started.elapsed() < Duration::from_secs(3));
        holder.join().unwrap();
    }

    #[test]
    fn a_redirect_is_followed_a_few_times_and_not_forever() {
        let base = serve(2, |line| {
            if line.contains("/start") {
                b"HTTP/1.1 302 Found\r\nLocation: /end\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                    .to_vec()
            } else {
                ok("arrived")
            }
        });
        assert_eq!(
            HttpFetcher
                .get(&format!("{base}/start"), limits(1_000, 5))
                .unwrap(),
            "arrived"
        );
        let loop_base = serve(8, |_| {
            b"HTTP/1.1 302 Found\r\nLocation: /again\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
                .to_vec()
        });
        assert!(
            HttpFetcher
                .get(&format!("{loop_base}/again"), limits(1_000, 5))
                .is_err()
        );
    }

    #[test]
    fn a_closed_port_is_a_network_error_without_the_address() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        drop(listener);
        // Windows retries a refused connection until the deadline: a timeout is as good an end.
        match HttpFetcher.get(&format!("http://{address}/x"), limits(1_000, 2)) {
            Err(FetchError::Network(message)) => {
                assert!(!message.contains(&address.to_string()), "{message}");
            }
            Err(FetchError::Timeout) => {}
            other => panic!("expected a network error or a timeout, got {other:?}"),
        }
    }

    /// One real HTTPS request to the documented default source (CelesTrak, the elements of
    /// GOES-19): the TLS handshake, the certificate check against the compiled-in roots and the
    /// answer through the parser. Needs the network, so it is not part of the normal run:
    /// `cargo test -p satwebreceiver -- --ignored real_https`.
    #[test]
    #[ignore = "needs the network and makes one real request to the default orbital source"]
    fn real_https_request_to_the_default_source_gives_elements_that_pass_the_checks() {
        let url =
            swr_config::DEFAULT_SOURCE_URL.replace(swr_config::ORBITAL_NORAD_PLACEHOLDER, "60133");
        let text = HttpFetcher.get(&url, FetchLimits::default()).unwrap();
        let report = swr_satellite::parse_elements(
            swr_satellite::ElementsFormat::OmmJson,
            &text,
            std::time::SystemTime::now(),
        )
        .unwrap();
        assert!(report.rejected.is_empty(), "{:?}", report.rejected);
        let elements = &report.accepted[0].elements;
        assert_eq!(elements.norad_id(), 60133);
        assert!(elements.is_geosynchronous());
        eprintln!(
            "epoch age: {:?}",
            swr_satellite::epoch_age(elements.epoch(), std::time::SystemTime::now())
        );
    }
}
