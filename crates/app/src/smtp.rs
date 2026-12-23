// SPDX-License-Identifier: GPL-3.0-or-later

//! The SMTP submission of the e-mail channel of the alerts (task 319, ADR-039): one plain-text
//! message on one connection, with the destination policy of `outbound.rs`.
//!
//! Only the client side that the channel needs of RFC 5321 (SMTP), RFC 3207 (`STARTTLS`), RFC 4954
//! (`AUTH`, with `PLAIN` and `LOGIN`) and RFC 8314 (implicit TLS). One deadline covers the name,
//! the connection and the whole exchange. The certificate is checked against the compiled-in
//! Mozilla roots. The password goes only over TLS, and without TLS the connection only goes to an
//! address inside. An error says neither an address nor what the server answered, only its code.

use std::io::{self, ErrorKind, Read, Write};
use std::net::{IpAddr, TcpStream};
use std::sync::Arc;
use std::time::{Duration, Instant};

use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use rustls::pki_types::{CertificateDer, ServerName};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use swr_alert::delivery::{DeliveryError, EmailMessage, Place, place_of};
use swr_config::SmtpSecurity;
use swr_core::Sensitive;

use crate::outbound::resolve;

/// The name given in `EHLO`: an address literal that says nothing about the station.
const CLIENT_NAME: &str = "[127.0.0.1]";
/// Most bytes of one reply of the server, all its lines together.
const REPLY_LIMIT: usize = 8_192;
/// Bytes encoded in each line of the body (76 characters, RFC 2045).
const LINE_BYTES: usize = 57;

/// A message and where it goes.
#[derive(Debug)]
pub struct Mail<'a> {
    /// The host of the server, checked with the configuration.
    pub host: &'a str,
    /// Its port.
    pub port: u16,
    /// How the connection is protected.
    pub security: SmtpSecurity,
    /// The user name and the password; `None` sends without a sign-in.
    pub sign_in: Option<(&'a str, &'a Sensitive<String>)>,
    /// The sender, checked with the configuration.
    pub from: &'a str,
    /// The recipients, checked with the configuration.
    pub to: &'a [String],
    /// The message.
    pub message: &'a EmailMessage,
    /// Whether the server may be on this computer or in a private network.
    pub allow_private: bool,
    /// One more accepted root certificate: the tests only.
    pub extra_root: Option<&'a CertificateDer<'static>>,
    /// The deadline of the whole exchange.
    pub timeout: Duration,
}

/// Sends the message to every recipient, or to none: one refused recipient refuses it before the
/// text is sent, so that another attempt repeats it to nobody.
pub fn send(mail: &Mail<'_>) -> Result<(), DeliveryError> {
    let deadline = Instant::now() + mail.timeout;
    let tcp = connect(mail, deadline)?;
    let mut session = if mail.security == SmtpSecurity::Tls {
        Session::new(secure(mail, tcp)?)
    } else {
        let plain = tcp.try_clone().map_err(|error| classify(&error))?;
        let mut session = Session::new(Box::new(plain));
        if mail.security == SmtpSecurity::StartTls {
            session.reply()?.expect(&[220])?;
            let offered = session.hello()?;
            // Never go on without protection, and never keep what came before it: both are ways to
            // tamper with the exchange.
            if !offered
                .iter()
                .any(|line| line.eq_ignore_ascii_case("STARTTLS"))
            {
                return Err(DeliveryError::TlsFailed);
            }
            session.command("STARTTLS")?.expect(&[220])?;
            if !session.received.is_empty() {
                return Err(DeliveryError::TlsFailed);
            }
            let mut session = Session::new(secure(mail, tcp)?);
            let offered = session.hello()?;
            return session.submit(mail, &offered);
        }
        session
    };
    session.reply()?.expect(&[220])?;
    let offered = session.hello()?;
    session.submit(mail, &offered)
}

fn connect(mail: &Mail<'_>, deadline: Instant) -> Result<Timed, DeliveryError> {
    let mut addresses = resolve(mail.host, mail.port, mail.allow_private, mail.timeout)?;
    if mail.security == SmtpSecurity::None {
        addresses.retain(|address| place_of(address.ip()) == Place::Private);
        if addresses.is_empty() {
            return Err(DeliveryError::DestinationRefused);
        }
    }
    let mut last = DeliveryError::ConnectionFailed;
    let mut left = u32::try_from(addresses.len()).unwrap_or(1);
    for address in addresses {
        // One dead address leaves time for the next one.
        let share = remaining(deadline).map_err(|error| classify(&error))? / left.max(1);
        left = left.saturating_sub(1);
        match TcpStream::connect_timeout(&address, share.max(Duration::from_millis(1))) {
            Ok(stream) => return Ok(Timed { stream, deadline }),
            Err(error) => last = classify(&error),
        }
    }
    Err(last)
}

/// The time to the deadline, or the error of a deadline that passed.
fn remaining(deadline: Instant) -> io::Result<Duration> {
    let left = deadline.saturating_duration_since(Instant::now());
    if left.is_zero() {
        Err(ErrorKind::TimedOut.into())
    } else {
        Ok(left)
    }
}

/// A connection whose every operation ends at the same deadline.
#[derive(Debug)]
struct Timed {
    stream: TcpStream,
    deadline: Instant,
}

impl Timed {
    fn try_clone(&self) -> io::Result<Self> {
        Ok(Self {
            stream: self.stream.try_clone()?,
            deadline: self.deadline,
        })
    }
}

impl Read for Timed {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.stream
            .set_read_timeout(Some(remaining(self.deadline)?))?;
        self.stream.read(buffer).map_err(timed_out)
    }
}

impl Write for Timed {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.stream
            .set_write_timeout(Some(remaining(self.deadline)?))?;
        self.stream.write(bytes).map_err(timed_out)
    }

    fn flush(&mut self) -> io::Result<()> {
        self.stream.flush()
    }
}

/// An expired socket timeout is `WouldBlock` on Unix and `TimedOut` on Windows.
fn timed_out(error: io::Error) -> io::Error {
    if error.kind() == ErrorKind::WouldBlock {
        ErrorKind::TimedOut.into()
    } else {
        error
    }
}

fn classify(error: &io::Error) -> DeliveryError {
    match error.kind() {
        ErrorKind::TimedOut | ErrorKind::WouldBlock => DeliveryError::Timeout,
        // What `rustls` reports about the certificate and the protocol.
        ErrorKind::InvalidData => DeliveryError::TlsFailed,
        _ => DeliveryError::ConnectionFailed,
    }
}

trait Duplex: Read + Write {}
impl<T: Read + Write> Duplex for T {}

/// The TLS client over the connection; the handshake is made by the first read or write.
fn secure(mail: &Mail<'_>, tcp: Timed) -> Result<Box<dyn Duplex>, DeliveryError> {
    let mut roots = RootCertStore {
        roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
    };
    if let Some(certificate) = mail.extra_root {
        roots
            .add(certificate.clone())
            .map_err(|_| DeliveryError::TlsFailed)?;
    }
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let config = ClientConfig::builder_with_provider(provider)
        .with_safe_default_protocol_versions()
        .map_err(|_| DeliveryError::TlsFailed)?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let bare = mail.host.trim_start_matches('[').trim_end_matches(']');
    let name = match bare.parse::<IpAddr>() {
        Ok(address) => ServerName::from(address),
        Err(_) => ServerName::try_from(bare.trim_end_matches('.').to_owned())
            .map_err(|_| DeliveryError::TlsFailed)?,
    };
    let client =
        ClientConnection::new(Arc::new(config), name).map_err(|_| DeliveryError::TlsFailed)?;
    Ok(Box::new(StreamOwned::new(client, tcp)))
}

/// A reply of the server: its code and the text of its lines.
struct Reply {
    code: u16,
    lines: Vec<String>,
}

impl Reply {
    fn expect(self, codes: &[u16]) -> Result<Self, DeliveryError> {
        if codes.contains(&self.code) {
            Ok(self)
        } else {
            Err(DeliveryError::of_smtp(self.code))
        }
    }
}

struct Session {
    stream: Box<dyn Duplex>,
    /// What arrived and was not read as a reply yet.
    received: Vec<u8>,
}

impl Session {
    fn new(stream: Box<dyn Duplex>) -> Self {
        Self {
            stream,
            received: Vec::new(),
        }
    }

    fn line(&mut self, budget: &mut usize) -> Result<String, DeliveryError> {
        loop {
            if let Some(end) = self.received.iter().position(|byte| *byte == b'\n') {
                let line: Vec<u8> = self.received.drain(..=end).collect();
                *budget = budget
                    .checked_sub(line.len())
                    .ok_or(DeliveryError::Failed)?;
                return Ok(String::from_utf8_lossy(&line).trim_end().to_owned());
            }
            if self.received.len() > *budget {
                return Err(DeliveryError::Failed);
            }
            let mut buffer = [0_u8; 1_024];
            let read = self
                .stream
                .read(&mut buffer)
                .map_err(|error| classify(&error))?;
            if read == 0 {
                return Err(DeliveryError::ConnectionFailed);
            }
            self.received.extend_from_slice(&buffer[..read]);
        }
    }

    fn reply(&mut self) -> Result<Reply, DeliveryError> {
        let mut budget = REPLY_LIMIT;
        let mut lines = Vec::new();
        loop {
            let line = self.line(&mut budget)?;
            let code = line
                .get(..3)
                .filter(|digits| digits.bytes().all(|b| b.is_ascii_digit()))
                .and_then(|digits| digits.parse().ok())
                .ok_or(DeliveryError::Failed)?;
            let more = line.as_bytes().get(3) == Some(&b'-');
            lines.push(line.get(4..).unwrap_or_default().to_owned());
            if !more {
                return Ok(Reply { code, lines });
            }
        }
    }

    fn write(&mut self, bytes: &[u8]) -> Result<(), DeliveryError> {
        self.stream
            .write_all(bytes)
            .and_then(|()| self.stream.flush())
            .map_err(|error| classify(&error))
    }

    fn command(&mut self, line: &str) -> Result<Reply, DeliveryError> {
        self.write(format!("{line}\r\n").as_bytes())?;
        self.reply()
    }

    /// `EHLO`; the extensions the server offers.
    fn hello(&mut self) -> Result<Vec<String>, DeliveryError> {
        let reply = self
            .command(&format!("EHLO {CLIENT_NAME}"))?
            .expect(&[250])?;
        Ok(reply.lines.into_iter().skip(1).collect())
    }

    fn sign_in(
        &mut self,
        user: &str,
        password: &Sensitive<String>,
        offered: &[String],
    ) -> Result<(), DeliveryError> {
        let offers = |mechanism: &str| {
            offered.iter().any(|line| {
                let mut words = line.split_ascii_whitespace();
                words
                    .next()
                    .is_some_and(|word| word.eq_ignore_ascii_case("AUTH"))
                    && words.any(|word| word.eq_ignore_ascii_case(mechanism))
            })
        };
        let reply = if offers("PLAIN") {
            let answer = STANDARD.encode(format!("\0{user}\0{}", password.expose()));
            self.command(&format!("AUTH PLAIN {answer}"))?
        } else if offers("LOGIN") {
            let mut reply = self.command("AUTH LOGIN")?;
            for answer in [user, password.expose().as_str()] {
                if reply.code != 334 {
                    break;
                }
                reply = self.command(&STANDARD.encode(answer))?;
            }
            reply
        } else {
            return Err(DeliveryError::AuthenticationFailed(None));
        };
        match reply.code {
            235 => Ok(()),
            code @ 500..=599 => Err(DeliveryError::AuthenticationFailed(Some(code))),
            code => Err(DeliveryError::of_smtp(code)),
        }
    }

    fn submit(&mut self, mail: &Mail<'_>, offered: &[String]) -> Result<(), DeliveryError> {
        let result = self.transaction(mail, offered);
        // The end is only a courtesy: an accepted message is delivered whatever happens to it.
        let _ = self.write(b"QUIT\r\n");
        result
    }

    fn transaction(&mut self, mail: &Mail<'_>, offered: &[String]) -> Result<(), DeliveryError> {
        if let Some((user, password)) = mail.sign_in {
            if mail.security == SmtpSecurity::None {
                return Err(DeliveryError::NotConfigured);
            }
            self.sign_in(user, password, offered)?;
        }
        self.command(&format!("MAIL FROM:<{}>", mail.from))?
            .expect(&[250])?;
        for recipient in mail.to {
            self.command(&format!("RCPT TO:<{recipient}>"))?
                .expect(&[250, 251])?;
        }
        self.command("DATA")?.expect(&[354])?;
        self.write(compose(mail).as_bytes())?;
        self.reply()?.expect(&[250])?;
        Ok(())
    }
}

/// The message with its final dot. The body is base64, so no line of it is long, starts with a dot
/// or needs an extension of the server.
fn compose(mail: &Mail<'_>) -> String {
    let EmailMessage {
        subject,
        date,
        id,
        text,
    } = mail.message;
    let domain = mail
        .from
        .rsplit_once('@')
        .map_or("localhost", |(_, domain)| domain);
    let mut data = format!(
        "From: SatWebReceiver <{}>\r\nTo: {}\r\nSubject: {subject}\r\nDate: {date}\r\n\
         Message-ID: <{id}@{domain}>\r\nAuto-Submitted: auto-generated\r\nMIME-Version: 1.0\r\n\
         Content-Type: text/plain; charset=utf-8\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        mail.from,
        mail.to.join(",\r\n "),
    );
    for line in text.replace('\n', "\r\n").as_bytes().chunks(LINE_BYTES) {
        data.push_str(&STANDARD.encode(line));
        data.push_str("\r\n");
    }
    data.push_str(".\r\n");
    data
}
