-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0007, retention history (task 171): one row for each run of a retention policy and one
-- row for each file the run removed or failed to remove. The history cannot be rebuilt from the
-- files (ADR-006), so the tables are part of every backup: the logical export covers every table.
-- Released: never edit; a change is a new migration.

CREATE TABLE retention_runs (
    -- Opaque identifier given when the run starts.
    id TEXT NOT NULL PRIMARY KEY,
    -- The policy (its identifier and name in the configuration when the run started).
    policy_id TEXT NOT NULL,
    policy_name TEXT NOT NULL,
    -- delete (tasks 223 and 224 add their actions).
    action TEXT NOT NULL,
    -- The criterion as "<key>=<limit>", for example maxAgeDays=30.
    criterion TEXT NOT NULL,
    -- scheduled or manual.
    run_trigger TEXT NOT NULL CHECK (run_trigger IN ('scheduled', 'manual')),
    -- Microseconds since the epoch, UTC.
    started_at INTEGER NOT NULL,
    -- NULL while the run is in progress, and for an interrupted run (the end is not known).
    ended_at INTEGER,
    -- NULL while the run is in progress.
    outcome TEXT CHECK (outcome IN ('completed', 'stopped', 'error', 'interrupted')),
    -- A safe message for a stopped or failed run (never a path of the station).
    outcome_detail TEXT,
    files_removed INTEGER NOT NULL CHECK (files_removed >= 0),
    bytes_released INTEGER NOT NULL CHECK (bytes_released >= 0),
    errors INTEGER NOT NULL CHECK (errors >= 0)
);

CREATE INDEX retention_runs_by_start ON retention_runs (started_at);

CREATE TABLE retention_removals (
    run_id TEXT NOT NULL REFERENCES retention_runs (id),
    -- From 1 in each run, in the order of the removals.
    seq INTEGER NOT NULL,
    at INTEGER NOT NULL,
    -- The identifier of the removed reference (no foreign key: the reference is gone).
    file_id TEXT NOT NULL,
    area TEXT NOT NULL,
    -- Relative to the directory of the area, "/" separated.
    path TEXT NOT NULL,
    size_bytes INTEGER NOT NULL CHECK (size_bytes >= 0),
    -- The original a derived version was removed with; NULL for a file the policy selected.
    dependant_of TEXT,
    -- removed, or failed (the file and its reference stay).
    outcome TEXT NOT NULL CHECK (outcome IN ('removed', 'failed')),
    -- The kind of the failure (never a path).
    error TEXT,
    PRIMARY KEY (run_id, seq)
);
