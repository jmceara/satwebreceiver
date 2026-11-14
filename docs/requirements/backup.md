# Requirements — backup, recovery, and retention

## Implement

Backup of the settings; backup of the metadata; backup of the important histories; restore;
integrity verification; recovery from invalid configurations; recovery after unexpected shutdown.

## Outside automatic backup

IQ files and images are not included in the automatic backup, since they can take up a lot of
space.

## Retention

- Configurable retention policies.
- Received files are never deleted without an explicit, configured policy.
- Besides deletion, a policy can compact old images losslessly or reduce their fidelity after a
  configurable age (owner decision of 2026-11-14; tasks 209 and 210,
  [ADR-018](../architecture/decisions/ADR-018-image-storage-tiers-and-reduced-fidelity-archival.md)).
  Both follow the retention rules: disabled by default, preview before enabling, audit of every
  file changed.

## Security

A backup file uploaded for restore is untrusted input: validate type, size, schema version, and
content before applying it ([../security/baseline.md](../security/baseline.md)).
