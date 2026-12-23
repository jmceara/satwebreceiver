-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0022, weather bulletins (task 212, ADR-019): the metadata and the retention index of the
-- classified EMWIN text bulletins that are kept. The text itself is a compressed file under
-- `<data>/bulletins/` named by the identifier. Tier A holds alerts (VTEC) until their expiry plus a
-- grace period, tier B the products the operator follows for a number of days, tier C the latest
-- bulletin per retention key; tier D (counted only) never reaches the database.
-- Released: never edit; a change is a new migration.

CREATE TABLE bulletins (
    -- SHA-256 of the bulletin bytes, lowercase hexadecimal: the duplicate key and the file name.
    id TEXT NOT NULL PRIMARY KEY,
    -- The EMWIN file name as received.
    name TEXT NOT NULL,
    -- 'A', 'B' or 'C'.
    tier TEXT NOT NULL CHECK (tier IN ('A', 'B', 'C')),
    -- The class name of the classification (alert, forecast, observation...).
    class TEXT NOT NULL,
    -- Issuing office (the CCCC of the WMO heading); empty when unknown.
    office TEXT NOT NULL DEFAULT '',
    -- The AWIPS product identifier; empty when there is none.
    product TEXT NOT NULL DEFAULT '',
    -- Issue time, microseconds since the epoch, UTC.
    issue_time INTEGER NOT NULL,
    -- Time of reception, microseconds since the epoch, UTC.
    received_at INTEGER NOT NULL,
    -- Tier A: the expiry of the event; tier B: the end of the retention; tier C: NULL.
    expires_at INTEGER,
    -- The UGC area codes the bulletin names (bounded text, blank separated).
    areas TEXT NOT NULL DEFAULT '',
    -- The VTEC event keys (blank separated); the year is not part of a key, so the age of an event
    -- is bounded by expires_at.
    event_keys TEXT NOT NULL DEFAULT '',
    -- Size of the bulletin, and of its compressed file, in octets.
    size_raw INTEGER NOT NULL,
    size_stored INTEGER NOT NULL
);

CREATE INDEX bulletins_tier_issue ON bulletins (tier, issue_time);
CREATE INDEX bulletins_tier_expiry ON bulletins (tier, expires_at);
CREATE INDEX bulletins_class_issue ON bulletins (class, issue_time);
CREATE INDEX bulletins_office ON bulletins (office, issue_time);

-- Which bulletin holds each retention key of tier C: one bulletin per key.
CREATE TABLE bulletin_keys (
    key TEXT NOT NULL PRIMARY KEY,
    bulletin_id TEXT NOT NULL REFERENCES bulletins (id) ON DELETE CASCADE
);

CREATE INDEX bulletin_keys_bulletin ON bulletin_keys (bulletin_id);
