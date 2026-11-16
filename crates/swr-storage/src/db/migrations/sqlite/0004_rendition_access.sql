-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0004, rendition access (task 219): when the zoom tiles of a product were last asked
-- for, so that the daily sweep deletes the tile pyramids nobody looks at. The tiles are regenerable
-- cache files: losing this table only delays their removal, and a deleted pyramid is rebuilt on the
-- next request.
-- Released: never edit; a change is a new migration.

CREATE TABLE rendition_access (
    -- The identifier of the stored file reference of the product (stored_files.id).
    file_id TEXT NOT NULL PRIMARY KEY REFERENCES stored_files (id) ON DELETE CASCADE,
    -- Microseconds since the epoch, UTC; written at most once per hour per product.
    last_access INTEGER NOT NULL
);

CREATE INDEX rendition_access_last_access ON rendition_access (last_access);
