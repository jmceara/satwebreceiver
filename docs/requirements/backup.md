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

## Security

A backup file uploaded for restore is untrusted input: validate type, size, schema version, and
content before applying it ([../security/baseline.md](../security/baseline.md)).
