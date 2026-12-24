# Interface schemas

| File | What it is |
|---|---|
| [ui-preferences.schema.json](ui-preferences.schema.json) | JSON Schema (2020-12) of the preference document of a user, with the layout of each dashboard style ([ADR-044](../../architecture/decisions/ADR-044-dashboard-styles-and-menu-variants.md), decisions 2 and 4) |
| [ui-preferences.example.json](ui-preferences.example.json) | A valid document |

`python scripts/check-ui-schemas.py` checks the example, the JSON block of the ADR and a set of invalid variations. Besides the schema it applies the
rules that a schema cannot express: unique instance identifiers, a place only for an existing instance, no place outside the columns of its
device class, no overlap, 48 instances per style, 48 KiB per document. The server (task 407: `crates/swr-api/src/preferences/validate.rs`, whose tests read the example file and refuse the same invalid variations) and the interface (task 408) apply the same rules and use the
same files in their tests. CI runs the script in the `docs` job ([ci.md](../../development/ci.md)).
