-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0009, reception quality history (task 226): per-minute aggregates of the numeric
-- reception and pipeline measurements. Operational history kept for a configurable number of days
-- (`monitoring.qualityHistory.keepDays`); it is not part of the backup set of received products
-- (docs/modules/app.md, "Quality history"), but the logical export covers every table.
-- Released: never edit; a change is a new migration.

CREATE TABLE quality_minute (
    -- The measurement name of the monitor, for example reception.sample_loss.
    name TEXT NOT NULL,
    -- Whole minutes since the epoch, UTC.
    minute INTEGER NOT NULL,
    -- NULL when no value was available in the minute (all samples were unavailable).
    min REAL,
    max REAL,
    mean REAL,
    last REAL,
    -- Values folded into the aggregate.
    samples INTEGER NOT NULL CHECK (samples >= 0),
    -- Samples in the minute for which the measurement was unavailable (never folded).
    unavailable INTEGER NOT NULL CHECK (unavailable >= 0),
    PRIMARY KEY (name, minute)
) WITHOUT ROWID;

-- The retention deletes by time across every name.
CREATE INDEX quality_minute_by_minute ON quality_minute (minute);

-- The names that have rows, with the minute of their newest row, so listing the names does not
-- scan the aggregates.
CREATE TABLE quality_series (
    name TEXT NOT NULL PRIMARY KEY,
    last_minute INTEGER NOT NULL
);
