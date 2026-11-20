-- SPDX-License-Identifier: GPL-3.0-or-later
-- Credential store, migration 0002 (task 118): the session life cycle. A session gets a public
-- identifier (never reused, so an event or an administration action that names it cannot reach a
-- later session), the client address and user-agent summary seen at sign-in, and the revocation
-- with its cause. The sessions of version 1 had none of these: they are dropped, and their users
-- sign in again. Released: never edit; a change is a new migration.

DROP INDEX sessions_by_user;
DROP TABLE sessions;

-- `token_hash` is the SHA-256 of the session token, in lowercase hexadecimal; the token itself is
-- never stored. Expiry is not stored: it follows from `created_at`, `last_used_at` and the
-- configured limits, so a shorter limit applies to the existing sessions too.
CREATE TABLE sessions (
    id INTEGER NOT NULL PRIMARY KEY AUTOINCREMENT,
    token_hash TEXT NOT NULL UNIQUE,
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    created_at INTEGER NOT NULL,
    last_used_at INTEGER NOT NULL,
    client_address TEXT NOT NULL,
    user_agent TEXT NOT NULL,
    revoked_at INTEGER,
    revoke_cause TEXT
);

CREATE INDEX sessions_by_user ON sessions (user_id);
