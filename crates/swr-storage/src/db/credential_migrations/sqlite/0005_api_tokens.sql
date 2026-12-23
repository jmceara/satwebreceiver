-- SPDX-License-Identifier: GPL-3.0-or-later
-- Credential store, migration 0005 (task 361, ADR-041 decision 3): the tokens of the external API.
-- `token_hash` is the SHA-256 of the whole token text in lowercase hexadecimal; the token is never
-- stored, and `prefix` keeps only its first 8 digits so that a list can tell tokens apart. `scopes`
-- is the comma-separated list of scope names of the closed catalog of `swr-auth`. Expiry is
-- mandatory. The owner is the user who created the token; removing the user removes its tokens.
-- Released: never edit; a change is a new migration.

CREATE TABLE api_tokens (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    name TEXT NOT NULL,
    token_hash TEXT NOT NULL UNIQUE,
    prefix TEXT NOT NULL,
    scopes TEXT NOT NULL,
    created_at INTEGER NOT NULL,
    expires_at INTEGER NOT NULL,
    last_used_at INTEGER,
    last_used_address TEXT,
    revoked_at INTEGER,
    revoke_cause TEXT
);

CREATE INDEX api_tokens_by_user ON api_tokens (user_id);
