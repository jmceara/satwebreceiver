# Network security

Listening, remote access, native HTTPS, reverse proxies, headers and cross-origin rules. Implemented
by tasks 024 and 124 in `swr-api` ([swr-api.md](../modules/swr-api.md#request-pipeline)); operator
settings: [configuration.md](../operations/configuration.md#options); how an operator reaches the
station from outside: [../user-guide/remote-access.md](../user-guide/remote-access.md).
Controls: [baseline](baseline.md#network).

## Listening and remote access

| Milestone | Accepted listen addresses |
|---|---|
| M1–M3 (no authentication) | Loopback by default; another address only with the opt-in of [ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md) (`network.allowUnauthenticatedRemote`, client network list). Removed by task 116 |
| ADR-031 onward | The default is `0.0.0.0` and the configured address is always used. While no administrator exists the API is open to the network; the first administrator (task 173) activates authentication. Do not expose the station to the internet before that. To keep a station on loopback set `network.listenAddress` to `127.0.0.1` |

Task 124 checked this rule and changed nothing in it: there is no refusal at start-up for a
non-loopback address and no fallback to loopback, with or without an administrator. What protects the
station is what the first administrator activates (sessions, permissions) and the transport options
below; an address that is reachable from the internet before the first administrator exists is the
operator's to avoid.

How the operator reaches the station, from the safest to the least (details and examples:
[remote-access.md](../user-guide/remote-access.md)):

1. **VPN** (WireGuard or similar) to the host or the local network, then any of the options below on
   the private side: recommended for access from the internet. The station needs no setting.
2. **SSH tunnel** to a loopback listener (`network.listenAddress` `127.0.0.1`): nothing else is
   exposed.
3. **Reverse proxy** that terminates HTTPS in front of the station, on the same host (the station on
   loopback) or on another one (the station on a LAN address, authentication active): see
   [Reverse proxy](#reverse-proxy). The proxy addresses are in `network.trustedProxies`.
4. **Native HTTPS** with the operator's certificate and private key, or with a certificate the station
   generates: see [Native HTTPS](#native-https).
5. **Plain HTTP on the local network**: the default, with no setting, as decided by
   [ADR-031](../architecture/decisions/ADR-031-open-network-access-by-default.md). There is no
   `allowInsecureHttp` option: a station with none of the above speaks plain HTTP and the interface
   does not claim otherwise. Never reach it from the internet this way.

## Native HTTPS

`network.https` is `off` (default), `files` or `generated`. It is read once, at start-up. A station
that is asked for HTTPS and cannot serve it (file missing, key that does not fit the certificate, port
taken) **does not start**: it never falls back to plain HTTP. HTTPS uses the same port plain HTTP would
use; with it there is no second port unless `network.httpRedirectPort` is set.

| Mode | Certificate | HSTS |
|---|---|---|
| `files` | The chain in `network.certificateFile` and the key in `network.privateKeyFile` (PEM, absolute paths), read at start-up; the first certificate of the file is the server's. Restart to renew | Sent |
| `generated` | A local certificate authority and a server certificate signed by it, created on first use in `<dataDir>/tls/` and kept: `authority.pem`, `authority-key.pem`, `server.pem`, `server-key.pem`, `state.json` | Not sent |

- **TLS settings** are those of `rustls` (the `ring` provider): TLS 1.3 and TLS 1.2, AEAD suites with
  forward secrecy only, no TLS 1.0/1.1, no compression, no renegotiation, no client certificate, ALPN
  `http/1.1`. The library's defaults are not widened.
- **Generated certificate.** The authority (ECDSA P-256, CA, ten years) is what a device is made to
  trust, once. The server certificate (ECDSA P-256, `serverAuth`, 825 days) covers `localhost`, the
  loopback addresses, the listen address when it is a specific one, this computer's host name and
  `<name>.local`, the address of this computer on its local network, and `network.allowedHosts`
  (names and IPv4 addresses). It is issued again, under the same authority, 30 days before it expires
  and whenever those names change: a device that trusts the authority keeps trusting the station. A
  lost or unreadable authority key means a new authority (the devices must trust it again). The
  authority fingerprint is the number a person compares.
- **Fingerprints** (SHA-256 of the certificate, uppercase hexadecimal pairs) are written in the log at
  every start (`Network` category, "HTTPS certificate") and served by `GET /api/v1/system/certificate`;
  the authority certificate is served by `GET /api/v1/system/certificate/authority` (a `.crt` file).
  Both are public: the certificate is public by nature (every client receives it) and a phone needs the
  authority before it can trust the station. A device that downloads the authority over a connection it
  does not yet trust must compare the fingerprint with the one in the log
  ([how a phone trusts it](../user-guide/remote-access.md#trusting-the-certificate-on-a-phone)).
- **Why no HSTS with the generated certificate.** A browser that remembered HSTS for a station refuses
  it, with no way to click through, when the certificate changes; the generated certificate is replaced
  by design (names, expiry, a lost authority). With the operator's certificate HSTS is sent:
  `Strict-Transport-Security: max-age=31536000` (one year, no `includeSubDomains`, no `preload`).
- **Private keys.** The generated keys are created readable by their owner only (`0600` on Linux; on
  Windows they take the access list of the data directory, see
  [hardening](hardening.md#windows-access-list)). The operator's key is only read; a key file
  that other users can read produces a `Warning` in the log, and stays one (task 122: public
  authority keys are often group-readable by design; the start-up audit is described in
  [file-protection](file-protection.md#start-up-permission-audit)). Keys and certificates are never in the configuration JSON, the API or the logs.
- **Redirect.** `network.httpRedirectPort` (default `0`, off) opens a plain HTTP listener, on the same
  address, whose only answer is a `307` to the `https` address of the `Host` the request named,
  `no-store`. The target is built **only** for an allowed host (loopback names, the listen address,
  `network.allowedHosts`); any other `Host` gets `421`, so it cannot be used as an open redirector. It
  needs `network.https` other than `off` and a port different from `network.port`.
- **Handshakes** are bounded: a connection that has not finished the TLS handshake in 10 seconds is
  closed, at most 128 handshakes run at once, and a client that speaks plain HTTP to the HTTPS port is
  dropped. A slow handshake never holds up the other clients.

## HTTPS address for a phone

A browser gives a page the compass and the tilt only by HTTPS ([ADR-047](../architecture/decisions/ADR-047-phone-access-by-https.md)).
`network.phoneHttpsPort` (default `8791`, `0` turns it off) opens a second address with the same API and interface, by HTTPS with the
generated certificate of `<dataDir>/tls/` (created on first use). It exists only with `network.https` `off`, a listening address that is
not a loopback one and a port other than `network.port`. The `Host` rule, sessions and permissions are those of the plain address; the
`Origin` scheme is `https`, no HSTS is sent and no proxy is trusted there. A port that is taken or a certificate that cannot be prepared is
a warning in the log and never stops the station. `GET /api/v1/system/certificate` answers `phonePort` (`null` without the address, and to
a request a proxy passed on). The plain address stays open to whoever reaches it: the second port protects the phone's connection only.

## Reverse proxy

A station often runs without TLS of its own, behind a reverse proxy that terminates HTTPS (HAProxy,
nginx, Caddy or similar), on the same host or on another. This is a first-class mode, with these rules.
**Nothing here applies until the proxy addresses are in `network.trustedProxies`.**

- **Trusted proxies.** `network.trustedProxies` is a list of addresses or networks in CIDR notation
  (`127.0.0.1`, `::1`, `10.0.0.0/24`); `0.0.0.0/0` and `::/0` are refused by the validation. Forwarding
  headers (`Forwarded`, `X-Forwarded-For`, `-Proto`, `-Host`) are read **only** when the TCP peer of the
  request is a trusted proxy; from anyone else they are ignored. `X-Real-IP` is never read (it only
  counts as a forwarding header).
- **Client address** (the address of the `Security` log and the key of the sign-in throttling of task
  121): the first address, reading `X-Forwarded-For` (or the `for=` of `Forwarded`) **from the right**,
  that is not itself a trusted proxy. A client that writes its own `X-Forwarded-For` is read past,
  because the proxy appended the real address after it. A hop that is not an address (`unknown`, an
  obfuscated identifier) leaves the client unknown and the address of the proxy is used. At most 64 hops
  are read. When the peer is not a trusted proxy the client is the peer.
- **Scheme.** The last `proto` of `Forwarded`, or the last value of `X-Forwarded-Proto`, from a trusted
  proxy: `https` makes the request secure. A secure request has its `Origin` checked with the `https`
  scheme (a plain request with `http`), gets the `__Host-swr_session` cookie with `Secure`
  ([authentication](authentication.md#sessions)) and `Strict-Transport-Security`. A proxy that
  terminates HTTPS and does not send the scheme makes every sign-in answer `403
  api.origin_not_allowed`: the proxy configuration must send it (see the examples).
- **Host.** From a trusted proxy, the last `host` of `Forwarded` or value of `X-Forwarded-Host` is the
  name the browser used and is the one checked against the host rules; the proxy's own `Host` is then
  not checked. Without it, `Host` is checked. Either way the name must be allowed: put the public name
  in `network.allowedHosts`.
- **First access.** A request is "from the machine itself" (no setup code,
  [authentication](authentication.md#first-access)) when its peer is loopback and it carries **no
  forwarding header** (a proxy that is not trusted would make every client look local), or when its
  peer is a trusted proxy that reported a client address and that address is loopback. A trusted proxy
  that reports no client makes every client unknown, and none is local.
- **WebSocket** (`/api/v1/ws`) goes through the proxy like any request: the handshake has the same
  `Origin` rule, and the page uses `wss` when it is `https`. The proxy must pass the upgrade (`Upgrade`
  and `Connection`) and keep an idle connection longer than the server's ping interval (20 s; an
  unanswered ping closes the connection after 60 s): the read timeout of the proxy must be at least
  90 s (the examples use one hour).
- **Event stream of the external API** (`GET /api/external/v1/events`, task 365, long-lived server-sent
  events). The station answers with `Content-Type: text/event-stream`, `Cache-Control: no-cache,
  no-transform` and `X-Accel-Buffering: no`, with no `Content-Length` (chunked), and writes at least a
  comment every 20 s. For the stream to reach the client as it is written, the proxy must not buffer or
  compress the response and must keep the connection idle for longer than 20 s: nginx honours
  `X-Accel-Buffering: no` unless `proxy_ignore_headers` lists it (otherwise `proxy_buffering off` on that
  location), with `proxy_http_version 1.1` and a `proxy_read_timeout` over 20 s (the examples use one
  hour); HAProxy needs `timeout server` over 20 s (60 s in the examples) and no `compression` for
  `text/event-stream`; Caddy flushes `text/event-stream` by itself. A proxy that buffers the answer
  delivers the events late or in bursts, and one that closes an idle connection makes the client
  reconnect with `Last-Event-ID`, which the station resumes inside its memory of 1 024 events. The
  station has no CORS: a page of another site must call the API from its own server. These settings were
  checked against the station's headers and its keep-alive, not against a real nginx, HAProxy or Caddy
  (none was available for the task).
- **PROXY protocol** (HAProxy `send-proxy`) is **not** implemented: `X-Forwarded-For` carries the same
  information over HTTP, and a parser of a binary prefix in front of HTTP is attack surface that the
  trusted-address check would have to guard anyway. It is reconsidered if a proxy that cannot add
  headers (a TCP-only load balancer) has to be supported.
- **The proxy** must overwrite, not append to, `X-Forwarded-Proto` and `X-Forwarded-Host`, and append
  to `X-Forwarded-For` (the right-to-left reading expects it). It must not remove the security headers
  of the station.
- **Public gallery** (task 274, [ADR-036](../architecture/decisions/ADR-036-public-gallery-anonymous-access.md)).
  Its images answer `Cache-Control: public, max-age=300`, so the proxy may cache them for five minutes; listings
  are `no-store`. To expose only the gallery, forward `/public`, `/assets/` and `/api/v1/public/` and keep the rest
  internal. Listing the proxy in `network.trustedProxies` gives each visitor its own request allowance.

## Outbound requests (task 110)

Until task 110 the application made no outbound connection. It now has **one** kind: the refresh of the orbital elements ([ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)). A second kind is decided and planned: TCP connections to the remote SDR sources the operator configured ([ADR-034](../architecture/decisions/ADR-034-remote-sdr-sources.md) decision 7, tasks 279–284). Since task 283 the only way the interface makes the server open such a connection on request is the *Test connection* action of a **saved** source (`config.change`, rate class `Heavy`): it never carries an address, uses the source's own timeouts, holds one connection place while it lasts and echoes no byte the server sent.

- **Off by default.** `antenna.orbitalData.enabled` is `false`; while it is, no request is made and the resource says `403 orbital.fetch_disabled`. Uploading a file needs no network.
- **Only configured addresses.** The URL of every request is built by the API from a source in `antenna.orbitalData.sources` (an `http` or `https` URL with no credentials, at most 512 bytes) and the NORAD numbers of the satellites the
  station knows. No request body, query parameter or header of the API carries a URL, so the refresh cannot be turned into a request to an address the operator did not write in the configuration. Redirects (at most three) go where the server says.
- **Bounded.** At most 40 requests per refresh, 0.5 s between them, a 20 s deadline, a 2 MiB body, one refresh at a time (`409 orbital.refresh_running`), a scheduled refresh no more often than the interval (at least one hour).
- **Nothing about the station leaves.** The request is a plain `GET` with the fixed `User-Agent` `SatWebReceiver`; no cookie, no credential, no location, no name; no proxy is read from the environment.
- **TLS** is `rustls` with the `ring` provider and the Mozilla roots compiled in; plain `http` is accepted for a mirror on the LAN and nothing marks it as unsafe in the answer, so an operator who uses one is trusting the network.
- **What is stored** is validated (checksums, ranges, epoch) and bounded: 64 satellites, 8 192 bytes each; text that does not pass is rejected and listed, never stored. The reading of an answer is bounded (1 MiB, 1 000 entries).
- A failed request is reported without the address (a status, a timeout, "the connection failed").

### Alert channels (task 318)

A third kind, from [ADR-039](../architecture/decisions/ADR-039-alert-subsystem.md) decision 5: the messages of the alert
[channels](../operations/configuration.md#alert-channels).

- **Off by default**, to the one address of the configuration. The API carries no address: the test uses the saved one
  (`alerts.manage`, one at a time).
- **Inside addresses refused.** Loopback, private, shared and unique local addresses need `allowPrivate`; link-local, multicast,
  unspecified and reserved ones are never allowed. The check is on the addresses the name resolved to, and the connection goes
  only to those that passed, so neither a name nor DNS rebinding leads inside. An IPv4 address in an IPv6 one is read as IPv4.
- **No redirect** is followed, to any host: the secret goes only to the configured address.
- **Bounded.** 64 records waiting, four attempts, 20 s each; the answer body is not read, and only its status is reported.
- **What leaves**: the alert as codes and values (rule, source, subjects such as a device or a client address, times) and the secret in its
  header. No station name, location or address.
- **The secret** is in the credential store, write-only in the API, in a type that is redacted when printed. The URL is in the
  configuration, readable with `config.view`, and is left out of the diagnostic bundle.

- **Telegram** (task 320). The one destination is `https://api.telegram.org`, fixed in the code: no setting or API field changes it, and
  the certificate is checked as for every request. The bot token is in the path of the request, so the address is built at each
  attempt from the credential store, held in a redacted type and never logged, returned or kept. Only the first 4 KiB of a refused
  answer is read, for `retry_after`; nothing of it is logged or returned. What leaves is the text of the alert (rule, source code,
  value, subjects, time) and the chat; no station name or location.
- **ntfy** (task 321). The destination is the saved server with the topic, under the same policy as the webhook: HTTP or HTTPS, no
  user name in the address, no query, no redirect, and an address on this computer or in the local network only with `allowPrivate`
  (a self-hosted server on the LAN must be allowed on purpose). The optional access token is sent as a bearer credential from the
  credential store, held in a redacted type; the topic is as good as a password on a public server, so like the address it is left out of
  the diagnostic bundle and of every log and answer. The answer body is not read. What leaves is the text of the alert, as for Telegram.

- **E-mail** (task 319). The one outbound connection that is not HTTP: SMTP to the saved host and port, to an address checked under the same
  policy. Implicit TLS or `STARTTLS`, with the certificate checked against the compiled-in roots; a server that does not offer `STARTTLS`, or that
  sends anything before the TLS, ends the attempt. Without TLS (`security` `none`) the destination must be on this computer or in the local network and
  no user name is accepted, so the password never travels in the clear. The password is read from the credential store at each attempt and held in a
  redacted type; the replies of the server are never logged or returned, only their code. The addresses accept no space, control character or
  bracket, so they cannot add a command or a header. What leaves is the text of the alert, as for Telegram, and the saved addresses.

## Host and Origin checks

- **Host allow-list:** `localhost`, `127.0.0.1`, `[::1]`, plus the names in `network.allowedHosts`
  (and the listen address itself). While a non-loopback address is in use, IP literals are also
  accepted, since DNS rebinding needs a name; a name must still be in `network.allowedHosts`. A request with another `Host` is refused with `421` before
  routing. This blocks DNS rebinding against the loopback server.
- **Origin:** `POST`, `PUT`, `PATCH`, `DELETE` and the WebSocket handshake require an `Origin`
  header whose host is in the allow-list and whose scheme matches the connection (`https` when the
  station serves HTTPS or a trusted proxy says the request was HTTPS, `http` otherwise); otherwise
  `403`.
- **Tokens (task 362):** `Host` is checked for a token request as for any other. A `GET` of the external API needs no `Origin`; a request that
  changes state or opens the WebSocket needs it whatever it carries (a token, a cookie), so no credential relaxes the rule.
- **No CORS:** the server never sends `Access-Control-Allow-*`; the frontend is same-origin.
  The API for third parties keeps this rule ([ADR-041](../architecture/decisions/ADR-041-public-api.md) decision 5, from task 362): its routes are only
  `GET`, take only a token, ignore the session cookie, and are not meant for pages of other sites.

## Security headers

On every response, from M1:

| Header | Value |
|---|---|
| `Content-Security-Policy` | `default-src 'self'; script-src 'self'; style-src 'self'; img-src 'self' data: blob:; font-src 'self'; connect-src 'self'; object-src 'none'; base-uri 'none'; frame-ancestors 'none'; form-action 'self'` |
| `X-Content-Type-Options` | `nosniff` |
| `Referrer-Policy` | `no-referrer` |
| `X-Frame-Options` | `DENY` |
| `Cross-Origin-Opener-Policy` | `same-origin` |
| `Cross-Origin-Resource-Policy` | `same-origin` |
| `Permissions-Policy` | `camera=(), microphone=(), geolocation=(self), accelerometer=(self), gyroscope=(self), magnetometer=(self), usb=()` |
| `Cache-Control` | `no-store` on `/api/`, except a handler that serves a validated private resource and sets its own (the product thumbnails, `private, max-age=300` with an `ETag`; the renditions and the image content, `private, max-age=86400` with an `ETag`); hashed static assets are cacheable |
| `Strict-Transport-Security` | `max-age=31536000` when the request is HTTPS through a trusted proxy that says so, or native HTTPS with the operator's certificate; never over plain HTTP and never with the generated certificate ([Native HTTPS](#native-https)) |

The frontend therefore loads nothing from external hosts (fonts and icons are bundled,
[ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)) and uses no inline
scripts. A future feature that needs geolocation (antenna alignment) changes `Permissions-Policy`
through its task, with the justification recorded.

## Connection limits

Task 343. Every listener (plain HTTP, HTTPS and the HTTP redirect) is served by its own accept loop
(`crates/swr-api/src/connections.rs`) over the HTTP/1 server of `hyper`, instead of `axum::serve`, which does not
expose these settings. `ConnectInfo`, the TLS acceptor and the graceful shutdown behave as before.

- **Header-read timeout** (`security.httpHeaderReadTimeoutSeconds`, 2 to 60, default 10). A client that has not sent
  a complete request line and headers in that time is closed (a slowloris client holds nothing for longer). The
  same timer runs while an open connection waits for its next request, so it is also the idle timeout of a kept-alive
  connection; there is no separate idle setting. It does not apply to bodies (bounded by the request timeout), to a
  handler, or to a WebSocket after the upgrade (its own ping and pong limits).
- **Connection limit** (`security.httpMaxConnections`, 16 to 4096, default 512, per listener). A connection beyond it
  is closed at once; the refusals are logged as one warning at most every 10 s, with their count. Keep it below the
  descriptor limit of the process (1024 by default on many Linux systems).
- A TLS client also has the 10 s handshake limit and a bound on simultaneous handshakes ([native HTTPS](#native-https)).

Both options are read when the server starts.

## Limits

Body size, query length, timeouts and WebSocket limits:
[api-conventions](../architecture/api-conventions.md). The review of every route against these
controls: [rest-review.md](rest-review.md) (task 119). Rate limiting: [rate-limiting.md](rate-limiting.md) (task 121).

The policy above is checked against the real embedded interface by the end-to-end test
`e2e/content-security-policy.spec.ts`: every route of the module registry, with its charts, canvas,
fonts and WebSocket, opens with no violation reported by the browser (task 119).
