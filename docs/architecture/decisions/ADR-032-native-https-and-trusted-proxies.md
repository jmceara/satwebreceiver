# ADR-032 — Native HTTPS, generated certificates and trusted reverse proxies

- **Status:** Accepted within task 124 (owner direction of 2026-11-20: HTTPS usable from a phone, reverse
  proxy as a first-class mode, no vendor promoted).
- **Date:** 2026-11-20
- **Related:** task 124, [ADR-031](ADR-031-open-network-access-by-default.md) (listening policy, unchanged),
  [ADR-030](ADR-030-orbital-data-sources-and-outbound-requests.md) (the rustls stack),
  [network-security.md](../../security/network-security.md), [baseline.md](../../security/baseline.md) (NET-6, NET-10).

## Context

The station speaks plain HTTP by default and is usually reached from a phone or a computer on the local network, or
behind a reverse proxy that terminates HTTPS. The sensors and the geolocation of the antenna alignment need a *secure
context* (HTTPS or `localhost`). The server already had the `Origin` rule for plain HTTP only, a cookie that becomes
`Secure` when a request carries `SecureTransport` (nothing set it), and a first-access rule that ignores loopback
when a forwarding header is present.

## Decision

1. **`network.https`** is `off` (default), `files` or `generated`. Asked-for HTTPS that cannot be served stops the
   start; plain HTTP is never the fallback. The same port serves it; `network.httpRedirectPort` optionally opens a
   plain listener that only redirects (`307`, allowed hosts only).
2. **One TLS stack:** `rustls` 0.23 with the `ring` provider (the stack of ADR-030), through `tokio-rustls`, with the
   library's default protocol versions and suites (TLS 1.3 and 1.2, forward secrecy). No OpenSSL, no `aws-lc-rs`.
3. **Generated certificates are two-level:** a local authority (ten years) that a device is made to trust once, and a
   server certificate (825 days) issued under it, issued again before it expires or when the names change. A single
   self-signed certificate would force every phone to trust it again at each renewal and is not accepted as an
   authority by every platform. Created with `rcgen`; the issued files are not parsed again (`state.json` keeps names
   and expiry), so no X.509 parser is added. Keys are `0600` on Linux.
4. **HSTS** is sent for the operator's certificate and for a request a trusted proxy says is HTTPS; **not** with the
   generated certificate, because replacing it by design would lock out a browser that remembered HSTS.
5. **Trusted proxies** (`network.trustedProxies`, CIDR, never `/0`): `Forwarded`/`X-Forwarded-*` are read only from
   them. Client address from the right of the chain; scheme and host from the last value. One layer per request builds
   a `RequestRoute`; `SecureTransport` is set from it, so the session cookie, HSTS and the `Origin` scheme follow what
   the browser used. A trusted proxy that reports no client makes every client unknown (none local), keeping the
   first-access rule of task 173 correct behind a same-host proxy.
6. **Not adopted:** the HAProxy PROXY protocol (headers carry the same information; a binary prefix parser is more
   attack surface), a TLS-terminating listener with SNI selection, OCSP, client certificates, automatic ACME.

## Consequences

- A phone can be made to trust the station with one authority file and a fingerprint comparison; the page is then a
  secure context. The authority private key is a sensitive file of the data directory (accepted risk in the threat
  model).
- Operators behind a proxy must configure three things (proxy address, public name, proxy headers) or the sign-in
  answers `403`/`421`; the guide has the checklist and examples.
- The certificate of the `files` mode is read at start-up; renewing it needs a restart.

## Alternatives considered

- `native-tls`/OpenSSL: a system library on every target, against the no-system-OpenSSL rule of the build.
- `aws-lc-rs`: a C++ toolchain and `cmake` on the Raspberry Pi targets, for no gain here.
- One self-signed certificate: simpler, but a new trust step at each renewal and refused as a trust anchor by some
  platforms when it is not a CA.
- Trusting forwarding headers from every loopback peer: a same-host proxy that is not meant to be trusted (or a local
  process) could then make any client look local or secure.

**Added by [ADR-047](ADR-047-phone-access-by-https.md) (task 444):** a second port, only HTTPS, for a phone, while the station speaks plain HTTP.
