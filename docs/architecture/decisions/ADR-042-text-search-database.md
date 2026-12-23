# ADR-042 — The received text is also recorded in a search database of its own, written from memory

- **Status:** Accepted. Written within task 376; reviewed by the owner and accepted as is on 2026-12-23
- **Date:** 2026-12-23

## Context

Weather bulletins are kept as one zlib file each with metadata in the application database (task 212,
[ADR-019](ADR-019-weather-bulletin-triage.md)); GOES DCS messages have no storage. Neither can be searched by text.
The owner wants a rich search screen over everything textual from the satellites (tasks 378 and 379), the
history is not to be imported, and writes to the SD card must be rare: records go to memory first and reach the
disk only after a configured time.

## Decision

1. **A copy for queries, in a file of its own.** `<data>/text-index.sqlite`, opened by the same `Database`
   (threads, integrity check, migration runner) with its own migration set, beside the metadata file. The bulletin
   files are still written and are the original; the index can be deleted and rebuilt from new reception.
2. **Behind a trait.** `TextStore`; SQLite is the default and the only engine now. The query side takes a plain
   Rust filter tree, not SQL text.
3. **RAM first.** A bounded buffer (records and bytes), a non-blocking push that drops the oldest record and counts
   it, one writer thread that writes the whole buffer in one transaction after an interval or a batch size and at
   shutdown. Queries merge database and buffer without duplicates (identifier boundary).
4. **FTS5, external content, with triggers**, over the text and the heading of each source.
5. **Retention** by days per source, by a size cap (oldest first) and, when the days are 0, by the tiers of task
   212. By default the text outlives its file.

## Consequences

- A power loss can lose at most one flush interval of index records; the files are unaffected.
- Text is stored twice (plain in the index, compressed in the file), plus the full-text index: about 5 times the
  compressed size per bulletin (an estimate); the size cap bounds it.
- No new dependency: FTS5 is in the bundled SQLite.
- The settings are flat `storage.textIndex*` keys.
- Other engines need a `TextStore` implementation and, for the full-text part, an equivalent of FTS5.

## Alternatives considered

- **A table in the metadata database.** One file less, but the full-text writes and a rebuild would share the file,
  the writer and the integrity check with the settings-adjacent data.
- **Writing every record at once.** Simple, but one SD write for every bulletin.
- **Flush-on-read** for the buffer. Every query would write; rejected for the SD card.
- **Importing the existing bulletins.** Decided against by the owner.
