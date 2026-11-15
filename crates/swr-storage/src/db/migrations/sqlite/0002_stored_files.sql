-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0002, stored files (task 087): one reference for each file the product store writes.
-- The file is the source of truth and the row is an index of it: a file without a row is
-- recovered by re-indexing, a row never exists without its file.
-- Released: never edit; a change is a new migration.

CREATE TABLE stored_files (
    -- First 32 hexadecimal characters of SHA-256 of "<area>/<path>": the same file always has
    -- the same identifier, so re-indexing cannot create a second reference.
    id TEXT NOT NULL PRIMARY KEY,
    area TEXT NOT NULL CHECK (area IN ('products', 'derived', 'cache')),
    -- Relative to the directory of the area, with "/" as separator.
    path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    -- Lowercase hexadecimal digest of the content, by the algorithm named next to it.
    checksum TEXT NOT NULL,
    checksum_algorithm TEXT NOT NULL,
    layout_version INTEGER NOT NULL,
    satellite TEXT,
    plugin TEXT NOT NULL,
    product_type TEXT NOT NULL,
    -- Microseconds since the epoch, UTC: the time of the product, or the time of its reception
    -- when the product carries none (then product_time_from_reception is 1).
    product_time INTEGER NOT NULL,
    product_time_from_reception INTEGER NOT NULL CHECK (product_time_from_reception IN (0, 1)),
    stored_at INTEGER NOT NULL,
    -- The reception (pipeline instance) that received it, when known.
    reception TEXT,
    -- The original a derived version comes from.
    parent_id TEXT REFERENCES stored_files (id),
    UNIQUE (area, path)
);

CREATE INDEX stored_files_by_time ON stored_files (satellite, product_time);
CREATE INDEX stored_files_by_type ON stored_files (product_type, product_time);
CREATE INDEX stored_files_by_parent ON stored_files (parent_id);
