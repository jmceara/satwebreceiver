-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0005, product metadata and history (task 093).
-- product_metadata: the source headers of a product (the key/value record delivered with it), as
-- received, with their original names. A copy: re-indexing reads them from the file again.
-- product_history: what happened to a product since its reception. Append-only and NOT rebuildable
-- from the files, so it is part of every backup (the logical export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE product_metadata (
    file_id TEXT NOT NULL REFERENCES stored_files (id) ON DELETE CASCADE,
    -- Position in the record, from 0: the order the producer wrote them in.
    position INTEGER NOT NULL CHECK (position >= 0),
    name TEXT NOT NULL,
    value TEXT NOT NULL,
    -- Bit 0: the value was cut to its limit. Bit 1: characters were replaced (invalid encoding
    -- or control characters).
    flags INTEGER NOT NULL DEFAULT 0 CHECK (flags >= 0),
    PRIMARY KEY (file_id, position)
);

CREATE TABLE product_history (
    file_id TEXT NOT NULL REFERENCES stored_files (id) ON DELETE CASCADE,
    -- Per product, from 1, assigned in the order the entries are appended.
    seq INTEGER NOT NULL CHECK (seq >= 1),
    -- Microseconds since the epoch, UTC.
    at INTEGER NOT NULL,
    -- Open set (received, stored, indexed, status_changed, reindexed, rendition_created,
    -- exported, and what later tasks add): the text is not constrained here.
    kind TEXT NOT NULL,
    -- A small JSON object (at most 1024 octets).
    detail TEXT NOT NULL,
    PRIMARY KEY (file_id, seq)
);
