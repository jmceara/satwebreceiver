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
| `v2.json` | 2 | Every `general` and `network` option of version 2 set to a value other than its default; `v1.json` migrates to the same values |

## Rejected documents

`invalid/` holds one document per validation rule (task 028), each rejected with a known path and
stable code; the table is in `crates/swr-config/tests/validation.rs` (a test fails when a file is
not in it), and the files seed the fuzz target `config_document`. Add a sample with every new rule.
Rules and codes: [docs/modules/swr-config.md](../../../docs/modules/swr-config.md#validation).
