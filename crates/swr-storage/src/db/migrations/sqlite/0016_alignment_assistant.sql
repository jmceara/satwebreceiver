-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0016, alignment assistant (task 115): where the operator is in the eight steps of the
-- alignment assistant, so a closed browser or another phone resumes the same session. One row at
-- most (the session of the station): it holds the step, the satellite chosen in step 1, when the
-- session started and when it was last changed, and when it was completed. No location, no reading
-- and no secret is stored here; the recorded positions are the entries of `alignment_log`.
-- Operator working state, small, kept in every backup (the logical export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE alignment_assistant (
    -- Always 1: there is one session at a time.
    id INTEGER NOT NULL PRIMARY KEY CHECK (id = 1),
    -- Microseconds since the Unix epoch, UTC.
    started_at INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    -- The step the operator is on, 1 to 8.
    step INTEGER NOT NULL CHECK (step BETWEEN 1 AND 8),
    -- The satellite profile chosen in the first step; NULL until one is chosen.
    satellite TEXT,
    -- When the operator completed the session; NULL while it is open.
    completed_at INTEGER
);
