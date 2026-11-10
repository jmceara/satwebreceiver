# Security baseline

Controls that apply from the first batch of code. Phase 12 deepens them; it does not introduce them.
Initial version: task 008 adds the threat model and the hardening documents.

## Network

- The initial configuration listens on a local address only (`127.0.0.1`).
- Remote access requires explicit configuration by the operator and active authentication. The
  system does not start exposed on the network without authentication configured.
- Support for HTTPS and for secure remote access mechanisms (reverse proxy, VPN, tunnel) is planned.
- No administrative interface is exposed without protection.

## REST API

- Validation of all inputs, with explicit types and limits.
- Authentication and authorization on all endpoints, except the strictly public and documented ones.
- Limits on request size and on request rate (rate limiting).
- Errors return a safe message, with no internal details; the detail goes to the log.
- Sessions are managed securely (expiration, invalidation on sign-out, cookies with secure
  attributes).

## WebSocket

Authentication and authorization on connection; message validation; message size limit; connection
limit; disconnection handling; protection against abuse; bounded queue per client.

## Files and commands

- Protection against path traversal: every path coming from outside is normalized and confined to
  the configured data directories.
- Protection against command injection: the application does not build shell commands with external
  data.
- Files received and sent (backup restore, IQ import) are validated for type, size and content
  before use.
- Data coming from the air is untrusted input: packet parsers and LRIT/HRIT file parsers validate
  sizes and limits, and are fuzz targets.

## Secrets and credentials

- Passwords and secrets are never in plain text in `satwebreceiver.json`, in the repository or in
  logs.
- Passwords are stored only as a hash produced by an algorithm designed for passwords; credential
  storage is separate, with restricted permissions.
- Logs do not record passwords, tokens or sensitive information.

## Operation

- Least privilege: the service does not run as administrator; access to the SDR is granted by a
  device permission rule.
- Configuration and credential files have restricted permissions.
- Resource limits: queues, connections, log size and disk usage are bounded.
- Backups and recovery after failures ([../requirements/backup.md](../requirements/backup.md)).
- Received files are never deleted without an explicit, configured retention policy.

## Dependencies

Automatic audit (`cargo audit`, `cargo deny`, frontend package audit) in CI; known vulnerabilities
are checked; abandoned libraries are avoided; updates are controlled.

## Change rule

Security settings are not modified without a justification recorded in the task. Relaxing a control
on this page requires an ADR.
