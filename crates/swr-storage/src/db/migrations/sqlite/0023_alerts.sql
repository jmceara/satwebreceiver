-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0023, alert history (task 313, ADR-039): one row for each alert the evaluator raised,
-- updated by its later records. Codes and values only, no text for people. The writer keeps the
-- table inside its bounds (count and age). Part of every backup (the logical export covers every
-- table).
-- Released: never edit; a change is a new migration.

CREATE TABLE alerts (
    -- `<run of the evaluator>-<number of the alert in it>`.
    id TEXT NOT NULL PRIMARY KEY,
    -- Identifier of the rule, its source, condition, threshold and severity when it fired.
    rule TEXT NOT NULL,
    source TEXT NOT NULL,
    rule_condition TEXT NOT NULL,
    threshold REAL,
    severity TEXT NOT NULL,
    -- The listed subjects, a JSON array of texts, and how many there were, listed or not.
    subjects TEXT NOT NULL,
    subject_count INTEGER NOT NULL,
    -- The last value read, for a rule on a value.
    last_value REAL,
    -- How many times the event happened, for a rule on an event.
    occurrences INTEGER NOT NULL,
    -- `active`, `resolved` or `withdrawn`.
    state TEXT NOT NULL,
    -- Microseconds since the epoch, UTC: when the condition began, when the alert was raised, its
    -- last repeat and how many there were, and when it cleared or stopped being followed.
    since_at INTEGER NOT NULL,
    raised_at INTEGER NOT NULL,
    repeated_at INTEGER,
    repeats INTEGER NOT NULL,
    ended_at INTEGER,
    -- When it was acknowledged and by whom.
    acknowledged_at INTEGER,
    acknowledged_by TEXT
);

CREATE INDEX alerts_by_time ON alerts (raised_at);
CREATE INDEX alerts_by_state ON alerts (state);
