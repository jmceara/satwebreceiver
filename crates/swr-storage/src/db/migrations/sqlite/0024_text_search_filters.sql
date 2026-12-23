-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0024, saved filters of the text search (task 378): the filter tree, columns, sort and
-- page size a user saved under a name, for one source. A user sees only their own rows; the name
-- is unique for each owner. The definition is compact JSON the API validated against the fields
-- catalogue when it was saved (the store only bounds its size). Part of every backup (the logical
-- export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE text_search_filters (
    id INTEGER NOT NULL PRIMARY KEY,
    -- Identifier of the user; 0 while authentication is not active (local use without sign-in).
    owner INTEGER NOT NULL,
    name TEXT NOT NULL,
    -- `bulletins` or `dcs`.
    source TEXT NOT NULL CHECK (source IN ('bulletins', 'dcs')),
    definition TEXT NOT NULL,
    -- Microseconds since the Unix epoch, UTC.
    created_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    UNIQUE (owner, name)
);
