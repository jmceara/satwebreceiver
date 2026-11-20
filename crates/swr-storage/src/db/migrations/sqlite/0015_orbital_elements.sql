-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0015, orbital elements (task 110): the latest orbital elements (TLE or OMM) kept for
-- each satellite the station knows, with the source they came from and when they were fetched or
-- uploaded. One row per NORAD catalog number: a newer epoch replaces the row, an older one never
-- does. The original text is kept as received (the two or three TLE lines, or the OMM object) and
-- parsed again when read. Orbital data are public and can be fetched again, but the age of what
-- the station used is part of its records, so the table is part of every backup (the logical
-- export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE orbital_elements (
    -- NORAD catalog number.
    norad_id INTEGER NOT NULL PRIMARY KEY,
    -- Object name when the source gave one; NULL otherwise.
    name TEXT,
    -- Epoch of the elements, microseconds since the Unix epoch, UTC.
    epoch INTEGER NOT NULL,
    -- `tle` or `omm-json`.
    format TEXT NOT NULL,
    -- The original text of the entry.
    data TEXT NOT NULL,
    -- Identifier of the configured source, or `upload` for a file the operator sent.
    source TEXT NOT NULL,
    -- When the station got them, microseconds since the Unix epoch, UTC.
    fetched_at INTEGER NOT NULL
);
