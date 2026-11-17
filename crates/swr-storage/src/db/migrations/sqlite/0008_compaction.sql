-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0008, lossless compaction (task 223, ADR-021 item 3): an image original may be stored
-- again as a smaller lossless file once its decoded pixels are verified identical. The stored-file
-- reference keeps the checksum of the received bytes and the checksum of the decoded pixels; the
-- journal of each file the retention compacts records what it did and lets a start after a crash
-- finish or undo a compaction that was cut. The columns are optional: a reference that was never
-- compacted has none of them.
-- Released: never edit; a change is a new migration.

-- The checksum of the bytes as received (the checksum column holds the bytes now stored).
ALTER TABLE stored_files ADD COLUMN received_checksum TEXT;
-- The checksum of the decoded pixels (width, height, depth and the samples), the same for the file
-- received and the file that replaced it.
ALTER TABLE stored_files ADD COLUMN pixel_checksum TEXT;
-- Microseconds since the epoch, UTC: when the file was compacted; NULL when it never was.
ALTER TABLE stored_files ADD COLUMN compacted_at INTEGER;
-- Microseconds since the epoch, UTC, and why, when the file was looked at and left as received
-- (not smaller by enough, or not an image the compaction takes): it is not tried again.
ALTER TABLE stored_files ADD COLUMN compaction_skipped_at INTEGER;
ALTER TABLE stored_files ADD COLUMN compaction_skipped TEXT;

-- Files a run did not remove (compacted, skipped by the compaction).
ALTER TABLE retention_runs ADD COLUMN files_skipped INTEGER NOT NULL DEFAULT 0;

-- One row for each compaction of one file by a run, the journal included: a row is `pending`
-- from before the first file is written until the reference is updated.
CREATE TABLE retention_compactions (
    run_id TEXT NOT NULL REFERENCES retention_runs (id),
    -- From 1 in each run, in the order of the files.
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    -- The identifier of the reference (no foreign key: the history outlives the reference).
    file_id TEXT NOT NULL,
    area TEXT NOT NULL,
    -- Relative to the directory of the area, "/" separated.
    path TEXT NOT NULL,
    -- The size of the file before, and after when it was compacted.
    size_before INTEGER NOT NULL CHECK (size_before >= 0),
    size_after INTEGER CHECK (size_after >= 0),
    -- The checksum of the bytes before, and of the new bytes once they are written.
    checksum_before TEXT NOT NULL,
    checksum_after TEXT,
    -- pending: in progress, or cut by a crash (the next start decides what to do);
    -- compacted; skipped (left as received, with its reason); failed (left as received).
    outcome TEXT NOT NULL CHECK (outcome IN ('pending', 'compacted', 'skipped', 'failed')),
    -- The kind of the reason of a skip or a failure (never a path).
    detail TEXT,
    PRIMARY KEY (run_id, seq)
);

CREATE INDEX retention_compactions_by_outcome ON retention_compactions (outcome);
