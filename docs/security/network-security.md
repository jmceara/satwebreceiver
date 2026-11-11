# Network security

Initial version: listening, remote access, headers and cross-origin rules. Deepened in task 124.
Controls: [baseline](baseline.md#network).

## Listening and remote access

| Milestone | Accepted listen addresses |
|---|---|
| M1–M3 (no authentication) | Loopback only (`127.0.0.1`, `::1`). Any other address is a configuration validation error. Remote viewing uses an SSH tunnel (`ssh -L <port>:127.0.0.1:<port> <host>`) |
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
  (and the listen address itself). A request with another `Host` is refused with `421` before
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
| `Cache-Control` | `no-store` on `/api/`; hashed static assets are cacheable |
| `Strict-Transport-Security` | `max-age=31536000` only when served over HTTPS (native or declared by a trusted proxy) |

The frontend therefore loads nothing from external hosts (fonts and icons are bundled,
[ADR-005](../architecture/decisions/ADR-005-frontend-visual-identity.md)) and uses no inline
scripts. A future feature that needs geolocation (antenna alignment) changes `Permissions-Policy`
through its task, with the justification recorded.

## Limits

Body size, timeouts and WebSocket limits: [api-conventions](../architecture/api-conventions.md).
Rate limiting: task 121.
