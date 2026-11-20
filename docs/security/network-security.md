# Network security

Initial version: listening, remote access, headers and cross-origin rules. Deepened in task 124.
Implemented by task 024 in `swr-api` ([swr-api.md](../modules/swr-api.md#request-pipeline)); operator
settings: [configuration.md](../operations/configuration.md#options).
Controls: [baseline](baseline.md#network).

## Listening and remote access

| Milestone | Accepted listen addresses |
|---|---|
| M1–M3 (no authentication) | Loopback by default; another address only with the opt-in of [ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md) (`network.allowUnauthenticatedRemote`, client network list). Removed by task 116 |
| Task 116 onward | Any address, when authentication is active (an enabled administrator exists, [authentication](authentication.md)). Otherwise the server listens on the loopback address of the same family on the configured port, the state is `Warning` (`network.remote_requires_authentication`) and the `Security` log names the configured address. A configuration that still carries the removed options is migrated by dropping them (schema version 2). Before an administrator exists, the zero-risk way to reach the station from another computer is an SSH tunnel (`ssh -L <port>:127.0.0.1:<port> <host>`) |

On a non-loopback address the operator chooses one of:

1. **VPN** (WireGuard or similar) to reach the host: recommended for access from the internet.
2. **Reverse proxy** with TLS (nginx, Caddy…) in front of a loopback listener: the proxy addresses
   are listed in `network.trustedProxies`; `X-Forwarded-For` and `X-Forwarded-Proto` are honored
   only from them.
3. **Native HTTPS** with a certificate and private key provided by the operator (paths in the
   configuration, key file with owner-only permissions). Library and certificate handling are
   decided in task 124.
4. **Plain HTTP on the LAN**, only with the explicit setting `network.allowInsecureHttp`; the
   interface shows a permanent warning. Never recommended for access from the internet.

## Outbound requests (task 110)

Until task 110 the application made no outbound connection. It now has **one** kind: the refresh of the orbital elements ([ADR-030](../architecture/decisions/ADR-030-orbital-data-sources-and-outbound-requests.md)).

- **Off by default.** `antenna.orbitalData.enabled` is `false`; while it is, no request is made and the resource says `403 orbital.fetch_disabled`. Uploading a file needs no network.
- **Only configured addresses.** The URL of every request is built by the API from a source in `antenna.orbitalData.sources` (an `http` or `https` URL with no credentials, at most 512 bytes) and the NORAD numbers of the satellites the
  station knows. No request body, query parameter or header of the API carries a URL, so the refresh cannot be turned into a request to an address the operator did not write in the configuration. Redirects (at most three) go where the server says.
- **Bounded.** At most 40 requests per refresh, 0.5 s between them, a 20 s deadline, a 2 MiB body, one refresh at a time (`409 orbital.refresh_running`), a scheduled refresh no more often than the interval (at least one hour).
- **Nothing about the station leaves.** The request is a plain `GET` with the fixed `User-Agent` `SatWebReceiver`; no cookie, no credential, no location, no name; no proxy is read from the environment.
- **TLS** is `rustls` with the `ring` provider and the Mozilla roots compiled in; plain `http` is accepted for a mirror on the LAN and nothing marks it as unsafe in the answer, so an operator who uses one is trusting the network.
- **What is stored** is validated (checksums, ranges, epoch) and bounded: 64 satellites, 8 192 bytes each; text that does not pass is rejected and listed, never stored. The reading of an answer is bounded (1 MiB, 1 000 entries).
- A failed request is reported without the address (a status, a timeout, "the connection failed").

## Host and Origin checks

- **Host allow-list:** `localhost`, `127.0.0.1`, `[::1]`, plus the names in `network.allowedHosts`
  (and the listen address itself). While a non-loopback address is in use, IP literals are also
  accepted, since DNS rebinding needs a name; a name must still be in `network.allowedHosts`. A request with another `Host` is refused with `421` before
  routing. This blocks DNS rebinding against the loopback server.
- **Origin:** `POST`, `PUT`, `PATCH`, `DELETE` and the WebSocket handshake require an `Origin`
  header whose host is in the allow-list and whose scheme matches the connection; otherwise `403`.
- **No CORS:** the server never sends `Access-Control-Allow-*`; the frontend is same-origin. A
  public API for third parties (M12) is decided separately.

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
| `Permissions-Policy` | `camera=(), microphone=(), geolocation=(), usb=()` |
| `Cache-Control` | `no-store` on `/api/`, except a handler that serves a validated private resource and sets its own (the product thumbnails, `private, max-age=300` with an `ETag`; the renditions and the image content, `private, max-age=86400` with an `ETag`); hashed static assets are cacheable |
| `Strict-Transport-Security` | `max-age=31536000` only when served over HTTPS (native or declared by a trusted proxy) |

The frontend therefore loads nothing from external hosts (fonts and icons are bundled,
[ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)) and uses no inline
scripts. A future feature that needs geolocation (antenna alignment) changes `Permissions-Policy`
through its task, with the justification recorded.

## Limits

Body size, query length, timeouts and WebSocket limits:
[api-conventions](../architecture/api-conventions.md). The review of every route against these
controls: [rest-review.md](rest-review.md) (task 119). Rate limiting: task 121.

The policy above is checked against the real embedded interface by the end-to-end test
`e2e/content-security-policy.spec.ts`: every route of the module registry, with its charts, canvas,
fonts and WebSocket, opens with no violation reported by the browser (task 119).
