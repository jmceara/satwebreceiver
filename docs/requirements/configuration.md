# Requirements — JSON configuration

## Main file

All main settings are kept in a JSON file named after the project:
`satwebreceiver.json` ([ADR-001](../architecture/decisions/ADR-001-project-identity.md)).

## Sections

General, Network, Interface, Security, SDR, Satellites, Antenna, Pipelines, Processing, Storage,
Images, Monitoring, Plugins.

## Configuration interface

All supported operational options can be administered through the web interface. Implement:
validation; default values; schema migration; backup; restore; validation before saving; atomic
write; recovery from invalid configurations.

## Security

Passwords and secrets are not stored in plain text in the JSON file. Credentials use an appropriate
storage mechanism ([../security/baseline.md](../security/baseline.md)).

## Persistence

- The JSON file is the main source of the settings.
- The database (SQLite by default; PostgreSQL or MariaDB chosen by the operator, ADR-024) may store
  metadata, histories, statistics, indexes, and operational information.
- The database does not replace the main configuration file.

Decision: [ADR-006](../architecture/decisions/ADR-006-persistence.md).
