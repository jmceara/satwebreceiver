-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0001, baseline (task 154): the migration bookkeeping and the store information.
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
