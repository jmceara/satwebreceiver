-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0025, interface preferences of each user (task 407, ADR-044 decision 4): one row for
-- each user holding the whole preference document (dashboard style, theme, density, menu variant,
-- the layout of each style) as JSON, with a revision the API compares before it writes. The user
-- lives in the credential database, so there is no foreign key: `user_created_at` tells a deleted
-- user's row from one the database later gave the same identifier. The API validates the JSON
-- against the schema of the ADR and bounds it at 48 KiB; it holds no secret. Part of every backup
-- (the logical export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE user_ui_preferences (
    user_id INTEGER NOT NULL PRIMARY KEY,
    -- Microseconds since the epoch, UTC: the creation time of the user this row belongs to.
    user_created_at INTEGER NOT NULL,
    -- 1 at the first write, plus one for each later write.
    revision INTEGER NOT NULL,
    json TEXT NOT NULL,
    -- Microseconds since the epoch, UTC.
    updated_at INTEGER NOT NULL
);
