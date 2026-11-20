-- SPDX-License-Identifier: GPL-3.0-or-later
-- Credential store, migration 0001 (task 116, ADR-015): the migration bookkeeping, the store
-- information, the users and their sessions. A separate file (`auth.sqlite`) from the metadata
-- database. Released: never edit; a change is a new migration.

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

-- `name` as entered; `name_key` the comparison form (ASCII lowercase), unique.
-- `password_hash` is an Argon2id PHC string: algorithm, parameters, salt and hash.
CREATE TABLE users (
    id INTEGER NOT NULL PRIMARY KEY,
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE,
    role TEXT NOT NULL CHECK (role IN ('viewer', 'operator', 'admin')),
    enabled INTEGER NOT NULL CHECK (enabled IN (0, 1)),
    password_hash TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    last_sign_in_at INTEGER
);

-- `token_hash` is the SHA-256 of the session token, in lowercase hexadecimal; the token itself is
-- never stored.
CREATE TABLE sessions (
    token_hash TEXT NOT NULL PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL
);

CREATE INDEX sessions_by_user ON sessions (user_id);
