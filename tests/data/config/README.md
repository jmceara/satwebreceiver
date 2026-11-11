# Configuration samples

One `satwebreceiver.json` sample per historical schema version, read by
`crates/swr-config/tests/document.rs`. Each must keep loading, through the migration chain, to the
values the test expects. A schema change that increments `schemaVersion` adds a sample of the new
version here and never edits an existing one. Schema reference:
[docs/operations/configuration.md](../../../docs/operations/configuration.md).

| File | Schema version | Content |
|---|---|---|
| `v1.json` | 1 | Every option of version 1 set to a value other than its default |
| `v1-unversioned.json` | none (read as 1, the oldest) | A file written before `schemaVersion` was required |
