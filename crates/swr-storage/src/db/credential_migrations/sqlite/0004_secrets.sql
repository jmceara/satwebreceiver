-- SPDX-License-Identifier: GPL-3.0-or-later
-- Credential store, migration 0004 (task 318, ADR-015 and ADR-039 decision 6): the secrets that
-- must be used in clear, such as the token of an alert delivery channel. `name` is a fixed name of
-- the application. The value is protected by the permissions of the file, like the rest of the
-- store. Released: never edit; a change is a new migration.

CREATE TABLE secrets (
    name TEXT NOT NULL PRIMARY KEY,
    value TEXT NOT NULL,
    updated_at INTEGER NOT NULL
);
