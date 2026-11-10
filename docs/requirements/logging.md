# Requirements — logs and diagnostics

Centralized logging system.

## Categories

System, SDR, Acquisition, Processing, Decoder, Satellite, Pipeline, Storage, Image, Network,
Security, Frontend.

## Features

Real-time viewing; filters; search; log levels; history; export; failure diagnostics.

## Restrictions

- Do not log passwords, tokens, or sensitive information.
- Log rotation and storage limits.
- On the critical reception paths there is no log per sample block; counters and metrics are used
  instead ([../architecture/data-flow.md](../architecture/data-flow.md)).

## Progressive delivery

Phase 1 (L005): logging system in the backend. Phase 3: Logs module in the interface.
