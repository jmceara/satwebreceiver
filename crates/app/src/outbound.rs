// SPDX-License-Identifier: GPL-3.0-or-later

//! The one place where the application makes an outbound HTTP request (ADR-030, ADR-039); the e-mail
//! channel (`smtp.rs`) takes its checked addresses from here ([`resolve`]). Two
//! callers: the orbital data (`orbital.rs`), a `GET` to a configured source, and the channels of the
//! alerts (`alerts/delivery.rs`), a `POST` to the saved address of the webhook or to Telegram.
//!
//! Every request has a global deadline, no cookies, no proxy read from the environment, the fixed
//! `User-Agent` [`USER_AGENT`] and the certificates checked against the compiled-in Mozilla roots.
//! A `POST` also follows no redirect, reads nothing of the answer but its status, and connects only
//! to an address that was checked after the name was resolved, so a name cannot lead inside the
//! network of the station by what it resolves to.

use std::net::{Ipv6Addr, SocketAddr};
use std::time::Duration;

use swr_alert::delivery::{DeliveryError, place_of};
use swr_core::Sensitive;
use ureq::config::Config;
use ureq::http::Uri;
use ureq::unversioned::resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver};
use ureq::unversioned::transport::{DefaultConnector, NextTimeout};

/// The `User-Agent` of the requests: the project name, nothing about the station or the user.
pub const USER_AGENT: &str = "SatWebReceiver";

/// The settings every request has.
pub fn config(timeout: Duration, redirects: u32) -> Config {
    ureq::Agent::config_builder()
        .timeout_global(Some(timeout))
        .max_redirects(redirects)
        .https_only(false)
        .proxy(None)
        .user_agent(USER_AGENT)
        .http_status_as_error(redirects > 0)
        .build()
}

/// The name resolves only to addresses the channel may not reach.
#[derive(Debug)]
struct Refused;

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the destination is not allowed")
    }
}

impl std::error::Error for Refused {}

/// Resolves a name and keeps the addresses that are allowed. The connection is made to what this
/// returns: the name is not resolved again.
#[derive(Debug, Default)]
struct CheckedResolver {
    inner: DefaultResolver,
    allow_private: bool,
}

impl Resolver for CheckedResolver {
    fn resolve(
        &self,
        uri: &Uri,
        config: &Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let mut allowed = self.empty();
        for address in &self.inner.resolve(uri, config, timeout)? {
            if place_of(address.ip()).is_allowed(self.allow_private) {
                allowed.push(*address);
            }
        }
        if allowed.is_empty() {
            return Err(ureq::Error::Other(Box::new(Refused)));
        }
        Ok(allowed)
    }
}

/// The addresses of `host` that a channel may reach, for a connection that is not HTTP. The caller
/// connects to one of them and does not resolve the name again.
pub fn resolve(
    host: &str,
    port: u16,
    allow_private: bool,
    timeout: Duration,
) -> Result<Vec<SocketAddr>, DeliveryError> {
    let uri: Uri = if host.parse::<Ipv6Addr>().is_ok() {
        format!("http://[{host}]:{port}/")
    } else {
        format!("http://{host}:{port}/")
    }
    .parse()
    .map_err(|_| DeliveryError::HostNotFound)?;
    let resolver = CheckedResolver {
        allow_private,
        ..CheckedResolver::default()
    };
    let limit = NextTimeout {
        after: timeout.into(),
        reason: ureq::Timeout::Resolve,
        ..NextTimeout::default()
    };
    let found = resolver
        .resolve(&uri, &config(timeout, 0), limit)
        .map_err(|error| classify(&error))?;
    Ok(found.iter().copied().collect())
}

/// A JSON message to the saved address of a channel.
#[derive(Debug)]
pub struct Post<'a> {
    /// The address, checked with the configuration.
    pub url: &'a str,
    /// A header with the secret of the channel.
    pub secret: Option<(&'a str, &'a Sensitive<String>)>,
    /// The body.
    pub json: &'a str,
    /// Whether the address may be on this computer or in a private network.
    pub allow_private: bool,
    /// The deadline of the whole exchange.
    pub timeout: Duration,
}

/// What the server answered, when the caller asked to read it.
#[derive(Debug)]
pub struct Answer {
    /// The HTTP status.
    pub status: u16,
    /// The first bytes of the body, as text; empty when it was not read.
    pub body: String,
}

/// Most bytes read from the body of an answer.
const ANSWER_LIMIT: u64 = 4_096;

/// Sends the message; a 2xx status is a delivery. The error says neither the address nor the
/// answer.
pub fn post_json(message: &Post<'_>) -> Result<(), DeliveryError> {
    let answer = exchange(message, false)?;
    match answer.status {
        200..=299 => Ok(()),
        status => Err(DeliveryError::of_status(status)),
    }
}

/// The same, and a refusal also hands over the start of the body of the answer, for the channel
/// that must read why (the wait asked for by the Bot API of Telegram).
pub fn post_json_reading(message: &Post<'_>) -> Result<(), (DeliveryError, String)> {
    let answer = exchange(message, true).map_err(|error| (error, String::new()))?;
    match answer.status {
        200..=299 => Ok(()),
        status => Err((DeliveryError::of_status(status), answer.body)),
    }
}

/// A plain-text message with its own headers (ntfy): the same rules as [`Post`].
#[derive(Debug)]
pub struct TextPost<'a> {
    /// The address, checked with the configuration.
    pub url: &'a str,
    /// The header that carries the secret, with its whole value (for example `Bearer ...`).
    pub secret: Option<(&'a str, &'a Sensitive<String>)>,
    /// Other headers: fixed names and ASCII values.
    pub headers: &'a [(&'a str, &'a str)],
    /// The body.
    pub text: &'a str,
    /// Whether the address may be on this computer or in a private network.
    pub allow_private: bool,
    /// The deadline of the whole exchange.
    pub timeout: Duration,
}

/// Sends the text; a 2xx status is a delivery. The error says neither the address nor the answer.
pub fn post_text(message: &TextPost<'_>) -> Result<(), DeliveryError> {
    let answer = exchange_with(
        &Post {
            url: message.url,
            secret: message.secret,
            json: message.text,
            allow_private: message.allow_private,
            timeout: message.timeout,
        },
        false,
        "text/plain; charset=utf-8",
        message.headers,
    )?;
    match answer.status {
        200..=299 => Ok(()),
        status => Err(DeliveryError::of_status(status)),
    }
}

fn exchange(message: &Post<'_>, read_body: bool) -> Result<Answer, DeliveryError> {
    exchange_with(message, read_body, "application/json", &[])
}

fn exchange_with(
    message: &Post<'_>,
    read_body: bool,
    content_type: &str,
    headers: &[(&str, &str)],
) -> Result<Answer, DeliveryError> {
    let agent = ureq::Agent::with_parts(
        config(message.timeout, 0),
        DefaultConnector::default(),
        CheckedResolver {
            allow_private: message.allow_private,
            ..CheckedResolver::default()
        },
    );
    let mut request = agent.post(message.url).header("Content-Type", content_type);
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    if let Some((name, secret)) = message.secret {
        request = request.header(name, secret.expose().as_str());
    }
    let mut response = request
        .send(message.json.as_bytes())
        .map_err(|error| classify(&error))?;
    let status = response.status().as_u16();
    let body = if read_body && !(200..=299).contains(&status) {
        response
            .body_mut()
            .with_config()
            .limit(ANSWER_LIMIT)
            .read_to_string()
            .unwrap_or_default()
    } else {
        String::new()
    };
    Ok(Answer { status, body })
}

fn classify(error: &ureq::Error) -> DeliveryError {
    use std::io::ErrorKind;
    match error {
        ureq::Error::Timeout(_) => DeliveryError::Timeout,
        ureq::Error::Io(io) if io.kind() == ErrorKind::TimedOut => DeliveryError::Timeout,
        // The resolver of the system reports an unknown name as an uncategorized error.
        ureq::Error::Io(io) if io.raw_os_error() == Some(HOST_NOT_FOUND) => {
            DeliveryError::HostNotFound
        }
        ureq::Error::Io(io) if io.kind() == ErrorKind::InvalidData => DeliveryError::TlsFailed,
        ureq::Error::HostNotFound => DeliveryError::HostNotFound,
        ureq::Error::Io(_) | ureq::Error::ConnectionFailed => DeliveryError::ConnectionFailed,
        ureq::Error::Tls(_) | ureq::Error::Rustls(_) => DeliveryError::TlsFailed,
        ureq::Error::Other(other) if other.is::<Refused>() => DeliveryError::DestinationRefused,
        _ => DeliveryError::Failed,
    }
}

/// `WSAHOST_NOT_FOUND`; other systems have no code for it and end as a failed connection.
const HOST_NOT_FOUND: i32 = 11_001;

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::sync::mpsc::{Receiver, channel};
    use std::thread;

    use super::*;

    /// Answers `count` requests with `reply` and hands over what each one said.
    fn serve(count: usize, reply: impl Into<String>) -> (u16, Receiver<String>) {
        let reply = reply.into();
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (tx, rx) = channel();
        thread::spawn(move || {
            for _ in 0..count {
                let Ok((mut stream, _)) = listener.accept() else {
                    return;
                };
                let mut text = String::new();
                let mut buffer = [0_u8; 4096];
                while !text.ends_with('}') {
                    match stream.read(&mut buffer) {
                        Ok(read) if read > 0 => {
                            text.push_str(&String::from_utf8_lossy(&buffer[..read]));
                        }
                        _ => break,
                    }
                }
                let _ = tx.send(text);
                let _ = stream.write_all(reply.as_bytes());
            }
        });
        (port, rx)
    }

    fn post(url: &str, allow_private: bool) -> Result<(), DeliveryError> {
        post_json(&Post {
            url,
            secret: Some(("Authorization", &Sensitive::new("Bearer canary".to_owned()))),
            json: r#"{"a":1}"#,
            allow_private,
            timeout: Duration::from_secs(5),
        })
    }

    #[test]
    fn a_message_is_one_json_post_with_the_secret_header() {
        let (port, seen) = serve(1, "HTTP/1.1 204 No Content\r\nConnection: close\r\n\r\n");
        assert_eq!(
            post(&format!("http://127.0.0.1:{port}/hook?x=1"), true),
            Ok(())
        );
        let request = seen.recv().unwrap();
        assert!(
            request.starts_with("POST /hook?x=1 HTTP/1.1\r\n"),
            "{request}"
        );
        let lower = request.to_ascii_lowercase();
        assert!(lower.contains("content-type: application/json\r\n"));
        assert!(lower.contains("user-agent: satwebreceiver\r\n"));
        assert!(lower.contains("authorization: bearer canary\r\n"));
        assert!(request.ends_with(r#"{"a":1}"#));
    }

    #[test]
    fn an_address_inside_is_refused_unless_allowed_and_the_worst_ones_always() {
        // Nothing may even connect: the listener stays without a connection.
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        listener.set_nonblocking(true).unwrap();
        let port = listener.local_addr().unwrap().port();
        for host in [
            "127.0.0.1",
            "localhost",
            "[::1]",
            "[::ffff:127.0.0.1]",
            "10.0.0.1",
            "192.168.0.1",
        ] {
            assert_eq!(
                post(&format!("http://{host}:{port}/"), false),
                Err(DeliveryError::DestinationRefused),
                "{host}"
            );
        }
        for host in [
            "169.254.169.254",
            "0.0.0.0",
            "[fe80::1]",
            "[::ffff:169.254.169.254]",
            "255.255.255.255",
        ] {
            assert_eq!(
                post(&format!("http://{host}:{port}/"), true),
                Err(DeliveryError::DestinationRefused),
                "{host}"
            );
        }
        assert!(listener.accept().is_err());
    }

    #[test]
    fn a_redirect_is_not_followed_and_an_error_status_is_told_apart() {
        let (other, reached) = serve(1, "HTTP/1.1 200 OK\r\nContent-Length: 0\r\n\r\n");
        let (port, _seen) = serve(
            1,
            format!(
                "HTTP/1.1 307 Temporary Redirect\r\nLocation: http://127.0.0.1:{other}/\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
            ),
        );
        assert_eq!(
            post(&format!("http://127.0.0.1:{port}/"), true),
            Err(DeliveryError::Redirected(307))
        );
        assert!(reached.try_recv().is_err());
        for (reply, error) in [
            (
                "HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                DeliveryError::Rejected(403),
            ),
            (
                "HTTP/1.1 503 Busy\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                DeliveryError::ServerFailed(503),
            ),
        ] {
            let (port, _seen) = serve(1, reply);
            assert_eq!(post(&format!("http://127.0.0.1:{port}/"), true), Err(error));
        }
    }

    #[test]
    fn a_server_that_never_answers_ends_in_a_timeout() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let result = post_json(&Post {
            url: &format!("http://127.0.0.1:{port}/"),
            secret: None,
            json: "{}",
            allow_private: true,
            timeout: Duration::from_millis(500),
        });
        assert_eq!(result, Err(DeliveryError::Timeout));
        drop(listener);
    }
}
