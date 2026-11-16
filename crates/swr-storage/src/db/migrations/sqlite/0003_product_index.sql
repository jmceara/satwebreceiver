-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0003, product index (task 088): one row per stored product with the attributes the
-- image manager organizes by. The file is the source of truth and the row is an index of it: the
-- table is rebuilt from the files by re-indexing, and nothing here is the only copy of anything.
-- Released: never edit; a change is a new migration.

CREATE TABLE product_index (
    -- The identifier of the stored file reference this row describes (stored_files.id).
    id TEXT NOT NULL PRIMARY KEY REFERENCES stored_files (id) ON DELETE CASCADE,
    -- NULL means the attribute is unknown: the product does not carry it. Never guessed.
    satellite TEXT,
    channel TEXT,
    region TEXT,
    product_type TEXT NOT NULL,
    format TEXT,
    -- complete, incomplete, in_progress or unknown (open set: a later protocol adds values
    -- without a schema break, the text is not constrained here).
    reception_status TEXT NOT NULL,
    -- image: a product the gallery shows as a picture; other: every other product.
    media TEXT NOT NULL,
    -- Microseconds since the epoch, UTC. When the product carries no time the reception time is
    -- used and time_from_reception is 1.
    product_time INTEGER NOT NULL,
    time_from_reception INTEGER NOT NULL CHECK (time_from_reception IN (0, 1)),
    width INTEGER,
    height INTEGER,
    bit_depth INTEGER,
    reception TEXT,
    indexed_at INTEGER NOT NULL
);

CREATE INDEX product_index_by_time ON product_index (product_time);
CREATE INDEX product_index_by_media_time ON product_index (media, product_time);
CREATE INDEX product_index_by_satellite ON product_index (satellite, product_time);
CREATE INDEX product_index_by_channel ON product_index (channel, product_time);
CREATE INDEX product_index_by_region ON product_index (region, product_time);
CREATE INDEX product_index_by_type ON product_index (product_type, product_time);
CREATE INDEX product_index_by_format ON product_index (format, product_time);
CREATE INDEX product_index_by_status ON product_index (reception_status, product_time);
