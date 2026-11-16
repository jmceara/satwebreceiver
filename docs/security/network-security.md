# Network security

Initial version: listening, remote access, headers and cross-origin rules. Deepened in task 124.
Implemented by task 024 in `swr-api` ([swr-api.md](../modules/swr-api.md#request-pipeline)); operator
settings: [configuration.md](../operations/configuration.md#options).
Controls: [baseline](baseline.md#network).

## Listening and remote access

| Milestone | Accepted listen addresses |
|---|---|
| M1–M3 (no authentication) | Loopback (`127.0.0.1`, `::1`) by default. Any other address, for example `0.0.0.0` or the LAN address, needs `network.allowUnauthenticatedRemote: true` ([ADR-016](../architecture/decisions/ADR-016-lan-access-before-authentication.md)); without it the configuration is rejected. While it is on: connections are accepted only from `network.allowedClientNetworks` (default loopback and private ranges), the state is `Warning` (`network.unauthenticated_remote`) and the interface shows a permanent banner. LAN trusted by the operator only; never forward the port to the internet. The zero-risk alternative is an SSH tunnel (`ssh -L <port>:127.0.0.1:<port> <host>`) |
| M4 onward | Any address, when authentication is active and an administrator exists. Otherwise the server falls back to loopback and reports the reason as a `Warning` state |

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

## Host and Origin checks

- **Host allow-list:** `localhost`, `127.0.0.1`, `[::1]`, plus the names in `network.allowedHosts`
  (and the listen address itself). With `allowUnauthenticatedRemote` on, IP literals are also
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

Body size, timeouts and WebSocket limits: [api-conventions](../architecture/api-conventions.md).
Rate limiting: task 121.
