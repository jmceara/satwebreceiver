// SPDX-License-Identifier: GPL-3.0-or-later

//! Native HTTPS (task 124, `docs/security/network-security.md#native-https`).
//!
//! Two sources of the certificate, chosen by `network.https`:
//!
//! - `files`: the certificate chain and the private key the operator provides (PEM).
//! - `generated`: a **local certificate authority** and a **server certificate** signed by it,
//!   created on first use and kept in `<dataDir>/tls/`. The authority is what a phone or a browser
//!   is made to trust, once; the server certificate (825 days, the longest Apple accepts for a
//!   certificate that is not from a public authority) is renewed by the station before it expires
//!   and whenever the names it must cover change, and the device keeps trusting it.
//!
//! The TLS settings are those of `rustls` with the `ring` provider: TLS 1.3 and TLS 1.2 with
//! forward-secret AEAD suites only, no renegotiation, no compression. No client certificate.
//! Private keys are written readable by their owner only.

use std::fmt;
use std::fs;
use std::io;
use std::net::{IpAddr, SocketAddr, UdpSocket};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use rcgen::{
    BasicConstraints, CertificateParams, DistinguishedName, DnType, ExtendedKeyUsagePurpose, IsCa,
    Issuer, KeyPair, KeyUsagePurpose,
};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use swr_config::HttpsMode;
use swr_core::ShutdownSignal;
use time::OffsetDateTime;
use tokio::net::{TcpListener, TcpStream};
use tokio::runtime::Handle;
use tokio::sync::{Semaphore, mpsc};
use tokio_rustls::TlsAcceptor;
use tokio_rustls::rustls::ServerConfig;
use tokio_rustls::rustls::crypto::ring;
use tokio_rustls::rustls::pki_types::pem::PemObject;
use tokio_rustls::rustls::pki_types::{CertificateDer, PrivateKeyDer};
use tokio_rustls::rustls::version::{TLS12, TLS13};
use tokio_rustls::server::TlsStream;

/// Validity of a generated server certificate, in days.
const LEAF_DAYS: i64 = 825;
/// The server certificate is issued again this many days before it expires.
const LEAF_RENEW_DAYS: i64 = 30;
/// Validity of the generated authority, in days.
const AUTHORITY_DAYS: i64 = 3650;
/// The authority is issued again this many days before it expires (the devices must trust the new
/// one).
const AUTHORITY_RENEW_DAYS: i64 = 90;
/// File names inside the directory of the generated material.
const AUTHORITY_CERT_FILE: &str = "authority.pem";
const AUTHORITY_KEY_FILE: &str = "authority-key.pem";
const SERVER_CERT_FILE: &str = "server.pem";
const SERVER_KEY_FILE: &str = "server-key.pem";
const STATE_FILE: &str = "state.json";
/// Longest wait for the handshake of a connection.
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(10);
/// Handshakes in progress at once; a connection beyond the limit is dropped.
const MAX_HANDSHAKES: usize = 128;
/// Connections that completed the handshake and wait for the server to take them.
const READY_QUEUE: usize = 64;

/// Why the HTTPS material could not be prepared. The message is for the operator and carries no key
/// material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsError(String);

impl TlsError {
    fn new(message: impl Into<String>) -> Self {
        Self(message.into())
    }
}

impl fmt::Display for TlsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for TlsError {}

/// What the station needs to prepare its HTTPS material.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TlsRequest {
    /// `files` or `generated`.
    pub mode: HttpsMode,
    /// The operator's certificate chain (`files`).
    pub certificate_file: PathBuf,
    /// The operator's private key (`files`).
    pub private_key_file: PathBuf,
    /// Where the generated material is kept (`generated`).
    pub directory: PathBuf,
    /// The names and addresses the generated certificate must cover (`generated`).
    pub names: Vec<String>,
}

/// Where the certificate came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum CertificateSource {
    /// The operator's certificate.
    Files,
    /// The certificate of the station's own authority.
    Generated,
}

/// What the interface and the log may say about the certificate. Nothing secret.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CertificateInfo {
    /// Where the certificate came from.
    pub source: CertificateSource,
    /// SHA-256 of the server certificate (DER), uppercase hexadecimal pairs separated by colons.
    pub fingerprint_sha256: String,
    /// SHA-256 of the authority certificate: what a device that is made to trust the station
    /// compares. Only for a generated certificate.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub authority_fingerprint_sha256: Option<String>,
    /// The names and addresses the generated certificate covers.
    pub names: Vec<String>,
    /// End of the validity of the generated server certificate, RFC 3339.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub not_after: Option<String>,
}

/// The prepared HTTPS material: the server configuration and what may be said about it.
#[derive(Clone)]
pub struct Tls {
    config: Arc<ServerConfig>,
    info: CertificateInfo,
    authority_pem: Option<Arc<str>>,
}

impl fmt::Debug for Tls {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Tls")
            .field("info", &self.info)
            .finish_non_exhaustive()
    }
}

impl PartialEq for Tls {
    fn eq(&self, other: &Self) -> bool {
        self.info == other.info
    }
}

impl Eq for Tls {}

impl Tls {
    /// Reads the operator's files, or loads or creates the generated material.
    pub fn prepare(request: &TlsRequest) -> Result<Self, TlsError> {
        match request.mode {
            HttpsMode::Off => Err(TlsError::new("HTTPS is not enabled")),
            HttpsMode::Files => from_files(&request.certificate_file, &request.private_key_file),
            HttpsMode::Generated => generated(&request.directory, &request.names),
        }
    }

    /// What may be said about the certificate.
    #[must_use]
    pub fn info(&self) -> &CertificateInfo {
        &self.info
    }

    /// The certificate of the authority of a generated certificate (PEM): what a device must
    /// trust. `None` for the operator's certificate.
    #[must_use]
    pub fn authority_pem(&self) -> Option<&str> {
        self.authority_pem.as_deref()
    }

    fn acceptor(&self) -> TlsAcceptor {
        TlsAcceptor::from(Arc::clone(&self.config))
    }
}

fn server_config(
    chain: Vec<CertificateDer<'static>>,
    key: PrivateKeyDer<'static>,
) -> Result<Arc<ServerConfig>, TlsError> {
    let mut config = ServerConfig::builder_with_provider(Arc::new(ring::default_provider()))
        .with_protocol_versions(&[&TLS13, &TLS12])
        .map_err(|e| TlsError::new(format!("the TLS versions are not available: {e}")))?
        .with_no_client_auth()
        .with_single_cert(chain, key)
        .map_err(|e| {
            TlsError::new(format!(
                "the certificate and the private key do not fit: {e}"
            ))
        })?;
    config.alpn_protocols = vec![b"http/1.1".to_vec()];
    Ok(Arc::new(config))
}

fn from_files(certificate: &Path, key: &Path) -> Result<Tls, TlsError> {
    let chain: Vec<CertificateDer<'static>> = CertificateDer::pem_file_iter(certificate)
        .map_err(|e| {
            TlsError::new(format!(
                "cannot read the certificate file {}: {e}",
                certificate.display()
            ))
        })?
        .collect::<Result<_, _>>()
        .map_err(|e| {
            TlsError::new(format!(
                "the certificate file {} is not a PEM certificate chain: {e}",
                certificate.display()
            ))
        })?;
    let Some(first) = chain.first() else {
        return Err(TlsError::new(format!(
            "the certificate file {} holds no certificate",
            certificate.display()
        )));
    };
    let key_der = PrivateKeyDer::from_pem_file(key).map_err(|e| {
        TlsError::new(format!(
            "cannot read a private key from {}: {e}",
            key.display()
        ))
    })?;
    if let Some(warning) = key_file_too_open(key) {
        swr_logging::network!(warn, file = %key.display(), "{warning}");
    }
    let info = CertificateInfo {
        source: CertificateSource::Files,
        fingerprint_sha256: fingerprint(first.as_ref()),
        authority_fingerprint_sha256: None,
        names: Vec::new(),
        not_after: None,
    };
    Ok(Tls {
        config: server_config(chain.clone(), key_der)?,
        info,
        authority_pem: None,
    })
}

/// A warning when the private key file can be read by other users (Unix only; on Windows the file
/// inherits the access list of its directory, task 122).
#[cfg(unix)]
fn key_file_too_open(path: &Path) -> Option<&'static str> {
    use std::os::unix::fs::PermissionsExt;
    let mode = fs::metadata(path).ok()?.permissions().mode();
    (mode & 0o077 != 0).then_some(
        "the private key file can be read by other users; restrict it to the account that runs the station (mode 600)",
    )
}

#[cfg(not(unix))]
fn key_file_too_open(_path: &Path) -> Option<&'static str> {
    None
}

/// SHA-256 as uppercase hexadecimal pairs separated by colons.
#[must_use]
pub fn fingerprint(der: &[u8]) -> String {
    let digest = Sha256::digest(der);
    let mut text = String::with_capacity(digest.len() * 3);
    for (index, byte) in digest.iter().enumerate() {
        if index > 0 {
            text.push(':');
        }
        text.push_str(&format!("{byte:02X}"));
    }
    text
}

/// What is kept next to the generated files to know when they are still good.
#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct State {
    names: Vec<String>,
    leaf_not_after: i64,
    authority_not_after: i64,
}

fn distinguished_name(common_name: &str) -> DistinguishedName {
    let mut name = DistinguishedName::new();
    name.push(DnType::OrganizationName, "SatWebReceiver");
    name.push(DnType::CommonName, common_name);
    name
}

/// The parameters of the authority. The authority certificate on disk is signed once; leaf
/// certificates are signed later with an issuer rebuilt from these same parameters and the stored
/// key, so its name and key identifier match the stored certificate.
fn authority_params() -> CertificateParams {
    let mut params = CertificateParams::default();
    params.distinguished_name = distinguished_name("SatWebReceiver local authority");
    params.is_ca = IsCa::Ca(BasicConstraints::Constrained(0));
    params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
    params
}

fn generation_error(error: &rcgen::Error) -> TlsError {
    TlsError::new(format!("cannot generate the certificate: {error}"))
}

fn io_error(what: &str, path: &Path, error: &io::Error) -> TlsError {
    TlsError::new(format!("cannot {what} {}: {error}", path.display()))
}

fn generated(directory: &Path, requested: &[String]) -> Result<Tls, TlsError> {
    let names = certificate_names(requested);
    if names.is_empty() {
        return Err(TlsError::new(
            "the generated certificate has no name to cover",
        ));
    }
    fs::create_dir_all(directory)
        .map_err(|e| io_error("create the certificate directory", directory, &e))?;
    let now = OffsetDateTime::now_utc();
    let now_unix = now.unix_timestamp();
    let state: Option<State> = fs::read_to_string(directory.join(STATE_FILE))
        .ok()
        .and_then(|text| serde_json::from_str(&text).ok());
    let read = |name: &str| fs::read_to_string(directory.join(name)).ok();

    // The authority: kept while it is valid for long enough and its files are readable.
    let kept_authority = state
        .as_ref()
        .filter(|s| s.authority_not_after > now_unix + AUTHORITY_RENEW_DAYS * 86_400)
        .and_then(|_| {
            let cert = read(AUTHORITY_CERT_FILE)?;
            let key = KeyPair::from_pem(&read(AUTHORITY_KEY_FILE)?).ok()?;
            Some((cert, key))
        });
    let (authority_pem, authority_key, authority_not_after, renewed_authority) =
        match kept_authority {
            Some((pem, key)) => (
                pem,
                key,
                state.as_ref().map_or(0, |s| s.authority_not_after),
                false,
            ),
            None => {
                let key = KeyPair::generate().map_err(|e| generation_error(&e))?;
                let mut params = authority_params();
                params.not_before = now - time::Duration::days(1);
                params.not_after = now + time::Duration::days(AUTHORITY_DAYS);
                let not_after = params.not_after.unix_timestamp();
                let cert = params.self_signed(&key).map_err(|e| generation_error(&e))?;
                let pem = cert.pem();
                write_file(&directory.join(AUTHORITY_CERT_FILE), pem.as_bytes(), false)?;
                write_file(
                    &directory.join(AUTHORITY_KEY_FILE),
                    key.serialize_pem().as_bytes(),
                    true,
                )?;
                (pem, key, not_after, true)
            }
        };

    // The server certificate: kept while the names are the same and it is not about to expire.
    let kept_leaf = state
        .as_ref()
        .filter(|s| {
            !renewed_authority
                && s.names == names
                && s.leaf_not_after > now_unix + LEAF_RENEW_DAYS * 86_400
        })
        .and_then(|s| {
            Some((
                read(SERVER_CERT_FILE)?,
                read(SERVER_KEY_FILE)?,
                s.leaf_not_after,
            ))
        });
    let leaf = kept_leaf.and_then(|(cert, key, not_after)| {
        let chain = chain_from_pem(&cert, &authority_pem).ok()?;
        let key = PrivateKeyDer::from_pem_slice(key.as_bytes()).ok()?;
        let config = server_config(chain.clone(), key).ok()?;
        Some((chain, config, not_after))
    });
    let (chain, config, leaf_not_after) = match leaf {
        Some(found) => found,
        None => {
            let key = KeyPair::generate().map_err(|e| generation_error(&e))?;
            let mut params =
                CertificateParams::new(names.clone()).map_err(|e| generation_error(&e))?;
            params.distinguished_name = distinguished_name("SatWebReceiver station");
            params.is_ca = IsCa::NoCa;
            params.key_usages = vec![KeyUsagePurpose::DigitalSignature];
            params.extended_key_usages = vec![ExtendedKeyUsagePurpose::ServerAuth];
            params.use_authority_key_identifier_extension = true;
            params.not_before = now - time::Duration::days(1);
            params.not_after = now + time::Duration::days(LEAF_DAYS);
            let not_after = params.not_after.unix_timestamp();
            let issuer = Issuer::new(authority_params(), &authority_key);
            let cert = params
                .signed_by(&key, &issuer)
                .map_err(|e| generation_error(&e))?;
            let cert_pem = cert.pem();
            write_file(
                &directory.join(SERVER_CERT_FILE),
                cert_pem.as_bytes(),
                false,
            )?;
            let key_pem = key.serialize_pem();
            write_file(&directory.join(SERVER_KEY_FILE), key_pem.as_bytes(), true)?;
            let chain = chain_from_pem(&cert_pem, &authority_pem)?;
            let key_der = PrivateKeyDer::from_pem_slice(key_pem.as_bytes()).map_err(|e| {
                TlsError::new(format!("the generated key cannot be read back: {e}"))
            })?;
            (chain.clone(), server_config(chain, key_der)?, not_after)
        }
    };
    let new_state = State {
        names: names.clone(),
        leaf_not_after,
        authority_not_after,
    };
    let state_text = serde_json::to_string_pretty(&new_state)
        .map_err(|e| TlsError::new(format!("cannot write the certificate state: {e}")))?;
    write_file(&directory.join(STATE_FILE), state_text.as_bytes(), false)?;

    let authority_der = chain
        .get(1)
        .ok_or_else(|| TlsError::new("the authority certificate is missing from the chain"))?;
    let not_after = OffsetDateTime::from_unix_timestamp(leaf_not_after)
        .ok()
        .and_then(|date| {
            date.format(&time::format_description::well_known::Rfc3339)
                .ok()
        });
    let info = CertificateInfo {
        source: CertificateSource::Generated,
        fingerprint_sha256: fingerprint(chain[0].as_ref()),
        authority_fingerprint_sha256: Some(fingerprint(authority_der.as_ref())),
        names,
        not_after,
    };
    Ok(Tls {
        config,
        info,
        authority_pem: Some(Arc::from(authority_pem)),
    })
}

/// The server certificate and the authority certificate, in that order.
fn chain_from_pem(server: &str, authority: &str) -> Result<Vec<CertificateDer<'static>>, TlsError> {
    let mut chain = Vec::new();
    for text in [server, authority] {
        let der = CertificateDer::from_pem_slice(text.as_bytes())
            .map_err(|e| TlsError::new(format!("a generated certificate cannot be read: {e}")))?;
        chain.push(der);
    }
    Ok(chain)
}

/// Writes a file; a private key is created readable by its owner only.
fn write_file(path: &Path, contents: &[u8], private: bool) -> Result<(), TlsError> {
    use std::io::Write;
    let mut options = fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|e| io_error("write", path, &e))?;
    #[cfg(unix)]
    if private {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(fs::Permissions::from_mode(0o600))
            .map_err(|e| io_error("restrict", path, &e))?;
    }
    #[cfg(not(unix))]
    let _ = private;
    file.write_all(contents)
        .and_then(|()| file.sync_all())
        .map_err(|e| io_error("write", path, &e))
}

/// The names and addresses a generated certificate covers: those asked for, lowercase, without
/// duplicates and without any that a certificate cannot carry.
fn certificate_names(requested: &[String]) -> Vec<String> {
    let mut names: Vec<String> = requested
        .iter()
        .map(|name| name.trim().trim_end_matches('.').to_ascii_lowercase())
        .filter(|name| !name.is_empty())
        .filter(|name| is_certificate_name(name))
        .collect();
    names.sort();
    names.dedup();
    names
}

/// An IP address, or a host name of letters, digits, hyphens and dots.
fn is_certificate_name(name: &str) -> bool {
    name.parse::<IpAddr>().is_ok()
        || (name.len() <= 253
            && !name.starts_with(['-', '.'])
            && name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.')))
}

/// The names and addresses a generated certificate should cover: the loopback names, the listen address when it
/// is a specific one, this computer's host name (and `<name>.local`), the address this computer
/// uses to reach the local network, and the configured allowed hosts.
#[must_use]
pub fn default_names(listen: IpAddr, allowed_hosts: &[String]) -> Vec<String> {
    let mut names = vec![
        "localhost".to_owned(),
        "127.0.0.1".to_owned(),
        "::1".to_owned(),
    ];
    if !listen.is_unspecified() {
        names.push(listen.to_string());
    }
    if let Some(host) = system_host_name() {
        names.push(format!("{host}.local"));
        names.push(host);
    }
    if let Some(address) = primary_address() {
        names.push(address.to_string());
    }
    names.extend(allowed_hosts.iter().cloned());
    certificate_names(&names)
}

/// The host name of this computer, when it can be read without a system call outside the standard
/// library.
fn system_host_name() -> Option<String> {
    let name = if cfg!(windows) {
        std::env::var("COMPUTERNAME").ok()
    } else {
        fs::read_to_string("/etc/hostname")
            .ok()
            .map(|text| text.trim().to_owned())
            .or_else(|| std::env::var("HOSTNAME").ok())
    }?;
    let name = name.trim().to_ascii_lowercase();
    let valid = !name.is_empty()
        && name.len() <= 63
        && !name.starts_with(['-', '.'])
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'.'));
    valid.then_some(name)
}

/// The address of this computer on the network it would use to reach the outside. A UDP socket
/// that is "connected" only selects a route: nothing is sent.
fn primary_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_unspecified() && !address.is_loopback()).then_some(address)
}

/// The listener of the HTTPS server: accepts connections, completes the TLS handshake of each one
/// in its own task (a slow client does not hold up the others) and hands over the ready ones.
pub(crate) struct TlsListener {
    ready: mpsc::Receiver<(TlsStream<TcpStream>, SocketAddr)>,
    local: SocketAddr,
}

impl TlsListener {
    /// Starts accepting on `tcp`. The accepting task ends with the shutdown signal.
    pub(crate) fn start(
        tcp: TcpListener,
        tls: &Tls,
        shutdown: ShutdownSignal,
        runtime: &Handle,
    ) -> io::Result<Self> {
        let local = tcp.local_addr()?;
        let (sender, ready) = mpsc::channel(READY_QUEUE);
        runtime.spawn(accept_loop(tcp, tls.acceptor(), sender, shutdown));
        Ok(Self { ready, local })
    }
}

async fn accept_loop(
    tcp: TcpListener,
    acceptor: TlsAcceptor,
    sender: mpsc::Sender<(TlsStream<TcpStream>, SocketAddr)>,
    shutdown: ShutdownSignal,
) {
    let gate = Arc::new(Semaphore::new(MAX_HANDSHAKES));
    loop {
        let accepted = tokio::select! {
            accepted = tcp.accept() => accepted,
            () = shutdown.wait() => return,
            () = sender.closed() => return,
        };
        let (stream, peer) = match accepted {
            Ok(accepted) => accepted,
            Err(error) => {
                swr_logging::network!(warn, %error, "cannot accept a connection");
                // A resource limit (too many open files) is not helped by trying again at once.
                tokio::time::sleep(Duration::from_millis(100)).await;
                continue;
            }
        };
        let Ok(permit) = Arc::clone(&gate).try_acquire_owned() else {
            drop(stream);
            continue;
        };
        let acceptor = acceptor.clone();
        let sender = sender.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = stream.set_nodelay(true);
            match tokio::time::timeout(HANDSHAKE_TIMEOUT, acceptor.accept(stream)).await {
                Ok(Ok(secured)) => {
                    let _ = sender.send((secured, peer)).await;
                }
                Ok(Err(error)) => {
                    swr_logging::network!(debug, %peer, %error, "TLS handshake failed");
                }
                Err(_) => {
                    swr_logging::network!(debug, %peer, "TLS handshake timed out");
                }
            }
        });
    }
}

impl axum::serve::Listener for TlsListener {
    type Io = TlsStream<TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            match self.ready.recv().await {
                Some(connection) => return connection,
                // The accepting task ended (shutdown): no connection will come.
                None => std::future::pending::<()>().await,
            }
        }
    }

    fn local_addr(&self) -> io::Result<Self::Addr> {
        Ok(self.local)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp() -> tempfile::TempDir {
        tempfile::tempdir().unwrap()
    }

    fn request(directory: &Path, names: &[&str]) -> TlsRequest {
        TlsRequest {
            mode: HttpsMode::Generated,
            certificate_file: PathBuf::new(),
            private_key_file: PathBuf::new(),
            directory: directory.to_path_buf(),
            names: names.iter().map(|n| (*n).to_owned()).collect(),
        }
    }

    #[test]
    fn a_generated_certificate_is_created_then_kept() {
        let dir = temp();
        let first = Tls::prepare(&request(dir.path(), &["localhost", "127.0.0.1"])).unwrap();
        let again = Tls::prepare(&request(dir.path(), &["127.0.0.1", "LOCALHOST"])).unwrap();
        assert_eq!(
            first.info(),
            again.info(),
            "the same names keep the same certificate"
        );
        let info = first.info();
        assert_eq!(info.source, CertificateSource::Generated);
        assert_eq!(info.names, ["127.0.0.1", "localhost"]);
        assert_eq!(info.fingerprint_sha256.len(), 32 * 3 - 1);
        assert!(info.authority_fingerprint_sha256.is_some());
        assert!(
            first
                .authority_pem()
                .unwrap()
                .starts_with("-----BEGIN CERTIFICATE-----")
        );
        for file in [
            AUTHORITY_CERT_FILE,
            AUTHORITY_KEY_FILE,
            SERVER_CERT_FILE,
            SERVER_KEY_FILE,
            STATE_FILE,
        ] {
            assert!(dir.path().join(file).is_file(), "{file}");
        }
    }

    #[test]
    fn new_names_issue_a_new_server_certificate_under_the_same_authority() {
        let dir = temp();
        let first = Tls::prepare(&request(dir.path(), &["localhost"])).unwrap();
        let second = Tls::prepare(&request(dir.path(), &["localhost", "station.lan"])).unwrap();
        assert_ne!(
            first.info().fingerprint_sha256,
            second.info().fingerprint_sha256
        );
        assert_eq!(
            first.info().authority_fingerprint_sha256,
            second.info().authority_fingerprint_sha256,
            "a device that trusts the authority keeps trusting the station"
        );
        assert_eq!(second.info().names, ["localhost", "station.lan"]);
    }

    #[test]
    fn a_broken_or_missing_file_is_replaced_not_trusted() {
        let dir = temp();
        let first = Tls::prepare(&request(dir.path(), &["localhost"])).unwrap();
        fs::write(dir.path().join(SERVER_KEY_FILE), "not a key").unwrap();
        let second = Tls::prepare(&request(dir.path(), &["localhost"])).unwrap();
        assert_ne!(
            first.info().fingerprint_sha256,
            second.info().fingerprint_sha256
        );
        assert_eq!(
            first.info().authority_fingerprint_sha256,
            second.info().authority_fingerprint_sha256
        );
        fs::remove_file(dir.path().join(AUTHORITY_KEY_FILE)).unwrap();
        let third = Tls::prepare(&request(dir.path(), &["localhost"])).unwrap();
        assert_ne!(
            second.info().authority_fingerprint_sha256,
            third.info().authority_fingerprint_sha256,
            "a lost authority key means a new authority"
        );
    }

    #[cfg(unix)]
    #[test]
    fn private_keys_are_readable_by_their_owner_only() {
        use std::os::unix::fs::PermissionsExt;
        let dir = temp();
        Tls::prepare(&request(dir.path(), &["localhost"])).unwrap();
        for file in [AUTHORITY_KEY_FILE, SERVER_KEY_FILE] {
            let mode = fs::metadata(dir.path().join(file))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600, "{file}");
        }
    }

    #[test]
    fn the_operators_files_are_read_and_checked() {
        let dir = temp();
        Tls::prepare(&request(dir.path(), &["localhost"])).unwrap();
        let files = |cert: &str, key: &str| TlsRequest {
            mode: HttpsMode::Files,
            certificate_file: dir.path().join(cert),
            private_key_file: dir.path().join(key),
            directory: PathBuf::new(),
            names: Vec::new(),
        };
        let tls = Tls::prepare(&files(SERVER_CERT_FILE, SERVER_KEY_FILE)).unwrap();
        assert_eq!(tls.info().source, CertificateSource::Files);
        assert!(tls.authority_pem().is_none());
        assert!(tls.info().names.is_empty());
        let missing = Tls::prepare(&files("absent.pem", SERVER_KEY_FILE)).unwrap_err();
        assert!(missing.to_string().contains("absent.pem"), "{missing}");
        let wrong_key = Tls::prepare(&files(SERVER_CERT_FILE, AUTHORITY_KEY_FILE)).unwrap_err();
        assert!(wrong_key.to_string().contains("do not fit"), "{wrong_key}");
        fs::write(dir.path().join("empty.pem"), "").unwrap();
        let empty = Tls::prepare(&files("empty.pem", SERVER_KEY_FILE)).unwrap_err();
        assert!(
            empty.to_string().contains("no certificate") || empty.to_string().contains("PEM"),
            "{empty}"
        );
        let not_a_key = Tls::prepare(&files(SERVER_CERT_FILE, SERVER_CERT_FILE)).unwrap_err();
        assert!(not_a_key.to_string().contains("private key"), "{not_a_key}");
    }

    #[test]
    fn the_fingerprint_is_sha256_in_colon_separated_hexadecimal() {
        assert_eq!(
            fingerprint(b""),
            "E3:B0:C4:42:98:FC:1C:14:9A:FB:F4:C8:99:6F:B9:24:27:AE:41:E4:64:9B:93:4C:A4:95:99:1B:78:52:B8:55"
        );
    }

    #[test]
    fn default_names_cover_loopback_the_listen_address_and_the_allowed_hosts() {
        let names = default_names(
            "192.168.1.20".parse().unwrap(),
            &["Station.LAN".to_owned(), "bad name".to_owned()],
        );
        for expected in [
            "localhost",
            "127.0.0.1",
            "::1",
            "192.168.1.20",
            "station.lan",
        ] {
            assert!(names.iter().any(|n| n == expected), "{expected}: {names:?}");
        }
        assert!(!names.iter().any(|n| n == "bad name"));
        let unspecified = default_names("0.0.0.0".parse().unwrap(), &[]);
        assert!(!unspecified.iter().any(|n| n == "0.0.0.0"));
    }
}
