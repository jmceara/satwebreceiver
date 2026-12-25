# ADR-031 — Open network access by default

- **Status:** Accepted (owner decision, 2026-11-20)
- **Supersedes:** the listen-address fallback of NET-2 (task 116)

## Context

Stations run headless on a Raspberry Pi; nobody uses a browser on the same computer. The loopback
default and the fallback to loopback while no administrator exists made a fresh station unreachable
from the local network, and blocked the first-access flow of task 173 for remote setup.

## Decision

- `network.listenAddress` defaults to `0.0.0.0` (every IPv4 interface).
- The configured address is always used. There is no fallback to loopback and no `Warning` state
  `network.remote_requires_authentication`.
- While no administrator exists the API is open to every client that can reach the port, as it already
  is on loopback. A station whose accounts cannot be read is not in this case: it answers nobody
  ([authentication](../../security/authentication.md#accounts-that-cannot-be-read), task 451). Creating the first administrator activates authentication (task 173).
- The `Host` rules (NET-3) are unchanged: names must be in `network.allowedHosts`; IP literals are
  accepted while the listen address is not loopback.

## Consequences

- A new installation is reachable on the local network at once, and unprotected until the first
  administrator is created. Operators who need loopback only set `network.listenAddress` to `127.0.0.1`.
- The station must not be exposed to the internet before the first administrator exists
  ([network-security](../../security/network-security.md#listening-and-remote-access)).
