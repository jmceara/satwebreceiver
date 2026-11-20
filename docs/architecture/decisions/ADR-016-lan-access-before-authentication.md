# ADR-016 — LAN access before authentication exists (development exception)

- **Status:** Superseded — ended by task 116 (authentication): the options were removed and a
  non-loopback address is used only while authentication is active
- **Date:** 2026-11-11 (requested by the project owner)

## Context

The security baseline (task 008) rejected any non-loopback listen address until authentication
exists (control NET-2, milestone M4). The project owner needs to test the interface from other
computers on the local network during milestones M1–M3, before authentication is implemented.
Changing a baseline control requires an ADR ([../../security/baseline.md](../../security/baseline.md)).

## Decision

- **Default unchanged:** the server listens on `127.0.0.1` and nothing is exposed unless the operator
  asks.
- **Explicit opt-in, M1–M3 only.** A non-loopback `network.listenAddress` is accepted when
  `network.allowUnauthenticatedRemote` is `true`. The name states the risk; there is no shorter
  alias, no command-line shortcut and no environment override.
- **Compensating controls while the opt-in is on (new control NET-8):**
  1. Connections are accepted only from `network.allowedClientNetworks`, default: loopback and the
     private ranges (RFC 1918 IPv4, `169.254.0.0/16`, IPv6 `fe80::/10` and `fc00::/7`). Any other
     source address is closed before the HTTP layer.
  2. The `Host` allow-list also accepts IP literals (DNS rebinding needs a name); a name still has
     to be in `network.allowedHosts`. The `Origin` rule is unchanged.
  3. The server starts in the `Warning` state with reason `network.unauthenticated_remote`, logs it
     at start-up, and the interface shows a permanent banner.
  4. The setting and its use are never recommended for the internet: no port forwarding, no public
     address; documented in [../../security/network-security.md](../../security/network-security.md).
- **Ends at M4.** Task 116 removes `allowUnauthenticatedRemote`: from M4 a non-loopback address
  requires active authentication and an administrator account (original NET-2 conditions). A
  configuration still carrying the setting is migrated by dropping it and falling back to loopback
  until the administrator is created.

## Consequences

- Anyone on the allowed networks can use every endpoint without signing in, including device
  control (gain, Bias-T) and configuration; the threat model records this as an accepted risk for the
  development period (T1, T24).
- Release builds (0.4 and later) cannot expose an unauthenticated server.
- The client-network check and the warning state are small additions to the first server task.

## Alternatives considered

- SSH tunnel (kept as the zero-risk option in the documentation): does not serve test computers
  without SSH access.
- Wait for M4: blocks LAN testing for most of the project.
- Temporary shared token in the configuration: a half-built authentication scheme that would have to
  be removed again; rejected to keep one authentication design.
