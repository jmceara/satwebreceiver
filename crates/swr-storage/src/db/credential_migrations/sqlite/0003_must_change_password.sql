-- SPDX-License-Identifier: GPL-3.0-or-later
-- Credential store, migration 0003 (task 173): a user whose password an administrator set or reset
-- must choose their own at the next sign-in. `must_change_password` is 1 until the user changes
-- the password. Released: never edit; a change is a new migration.

ALTER TABLE users ADD COLUMN must_change_password INTEGER NOT NULL DEFAULT 0
    CHECK (must_change_password IN (0, 1));
