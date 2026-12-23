-- SPDX-License-Identifier: GPL-3.0-or-later
-- Text index store, migration 0001 (task 376): the migration bookkeeping, the store information, the
-- source catalogue, one table for each textual source (EMWIN bulletins, GOES DCS messages) with its
-- indexes and a full-text index (FTS5, external content) kept consistent by triggers in the same
-- transaction as the row. A separate file (`text-index.sqlite`) from the metadata database: the heavy
-- full-text writes and a rebuild stay away from it. Times are milliseconds since the epoch, UTC.
-- Released: never edit; a change is a new migration.

CREATE TABLE schema_migrations (
    version INTEGER NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    checksum TEXT NOT NULL,
    applied_at INTEGER NOT NULL,
    app_version TEXT NOT NULL
);

CREATE TABLE store_info (
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    created_at INTEGER NOT NULL,
    created_by TEXT NOT NULL,
    opened_at INTEGER NOT NULL,
    opened_by TEXT NOT NULL,
    in_use INTEGER NOT NULL CHECK (in_use IN (0, 1))
);

-- The sources of the index: the key the fields catalogue (task 378) and the screen (task 379) use.
CREATE TABLE text_sources (
    source TEXT NOT NULL PRIMARY KEY,
    title TEXT NOT NULL,
    table_name TEXT NOT NULL
);

INSERT INTO text_sources (source, title, table_name) VALUES
    ('bulletins', 'EMWIN weather bulletins', 'text_bulletins'),
    ('dcs', 'GOES DCS messages', 'text_dcs_messages');

-- One row for each EMWIN bulletin received. `id` is assigned by the application when the record
-- enters the memory buffer, in arrival order, and is the row identifier.
CREATE TABLE text_bulletins (
    id INTEGER NOT NULL PRIMARY KEY,
    -- Time of reception.
    received_at INTEGER NOT NULL,
    -- Issue time resolved from the heading (DDHHMM); the reception time when it is unknown.
    issued_at INTEGER NOT NULL,
    -- The spacecraft the product came from; empty when unknown.
    satellite TEXT NOT NULL DEFAULT '',
    -- The station or airport the bulletin reports (first retention key of that kind); may be empty.
    station TEXT NOT NULL DEFAULT '',
    -- T1T2A1A2ii of the WMO heading, and the issuing office (CCCC); empty when there is no heading.
    wmo_header TEXT NOT NULL DEFAULT '',
    office TEXT NOT NULL DEFAULT '',
    -- The AWIPS product identifier; empty when there is none.
    product TEXT NOT NULL DEFAULT '',
    -- The class name of the classification (alert, forecast, observation...).
    class TEXT NOT NULL DEFAULT '',
    -- The retention tier of task 212: 'A' to 'D'; 'D' is a bulletin the policy only counts.
    tier TEXT NOT NULL CHECK (tier IN ('A', 'B', 'C', 'D')),
    -- The EMWIN file name as received.
    name TEXT NOT NULL DEFAULT '',
    -- The heading words searched as text: TTAAii CCCC and the product identifier.
    header TEXT NOT NULL DEFAULT '',
    -- Size of the bulletin as received, in octets; the text may be shorter when truncated.
    size INTEGER NOT NULL,
    truncated INTEGER NOT NULL DEFAULT 0 CHECK (truncated IN (0, 1)),
    -- SHA-256 of the bulletin bytes (lowercase hexadecimal): the duplicate key.
    checksum TEXT NOT NULL,
    -- Name of the stored zlib file (the same SHA-256) while the file exists; NULL otherwise.
    file_id TEXT,
    text TEXT NOT NULL
);

CREATE UNIQUE INDEX text_bulletins_checksum ON text_bulletins (checksum);
CREATE INDEX text_bulletins_received ON text_bulletins (received_at);
CREATE INDEX text_bulletins_station ON text_bulletins (station, received_at);
CREATE INDEX text_bulletins_wmo ON text_bulletins (wmo_header, received_at);
CREATE INDEX text_bulletins_office ON text_bulletins (office, received_at);
CREATE INDEX text_bulletins_product ON text_bulletins (product, received_at);
CREATE INDEX text_bulletins_class ON text_bulletins (class, received_at);
CREATE INDEX text_bulletins_file ON text_bulletins (file_id) WHERE file_id IS NOT NULL;

CREATE VIRTUAL TABLE text_bulletins_fts USING fts5(
    header, text,
    content = 'text_bulletins', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 0'
);

CREATE TRIGGER text_bulletins_ai AFTER INSERT ON text_bulletins BEGIN
    INSERT INTO text_bulletins_fts (rowid, header, text) VALUES (new.id, new.header, new.text);
END;

CREATE TRIGGER text_bulletins_ad AFTER DELETE ON text_bulletins BEGIN
    INSERT INTO text_bulletins_fts (text_bulletins_fts, rowid, header, text)
    VALUES ('delete', old.id, old.header, old.text);
END;

-- One row for each GOES DCS message (filled by task 377).
CREATE TABLE text_dcs_messages (
    id INTEGER NOT NULL PRIMARY KEY,
    received_at INTEGER NOT NULL,
    -- The platform (DCP) address: eight hexadecimal digits.
    address TEXT NOT NULL,
    -- Carrier start and end, when the message states them.
    carrier_start INTEGER,
    carrier_end INTEGER,
    signal_dbm REAL,
    freq_offset_hz REAL,
    phase_noise_deg REAL,
    modulation TEXT NOT NULL DEFAULT '',
    data_rate INTEGER,
    channel INTEGER,
    spacecraft TEXT NOT NULL DEFAULT '',
    parity_errors INTEGER,
    -- 1 when the CRC of the message is correct, 0 when it is not, NULL when it was not checked.
    crc_ok INTEGER CHECK (crc_ok IS NULL OR crc_ok IN (0, 1)),
    size INTEGER NOT NULL,
    truncated INTEGER NOT NULL DEFAULT 0 CHECK (truncated IN (0, 1)),
    -- The raw payload bytes and its printable text form.
    payload BLOB,
    text TEXT NOT NULL
);

CREATE INDEX text_dcs_received ON text_dcs_messages (received_at);
CREATE INDEX text_dcs_address ON text_dcs_messages (address, received_at);
CREATE INDEX text_dcs_spacecraft ON text_dcs_messages (spacecraft, received_at);
CREATE INDEX text_dcs_channel ON text_dcs_messages (channel, received_at);

CREATE VIRTUAL TABLE text_dcs_messages_fts USING fts5(
    address, text,
    content = 'text_dcs_messages', content_rowid = 'id',
    tokenize = 'unicode61 remove_diacritics 0'
);

CREATE TRIGGER text_dcs_ai AFTER INSERT ON text_dcs_messages BEGIN
    INSERT INTO text_dcs_messages_fts (rowid, address, text) VALUES (new.id, new.address, new.text);
END;

CREATE TRIGGER text_dcs_ad AFTER DELETE ON text_dcs_messages BEGIN
    INSERT INTO text_dcs_messages_fts (text_dcs_messages_fts, rowid, address, text)
    VALUES ('delete', old.id, old.address, old.text);
END;
