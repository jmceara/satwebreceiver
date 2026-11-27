-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0020, recovery after an unexpected shutdown (task 158).
-- `operating_state`: the state the operator intends for each subject of a module (a pipeline
-- instance started or stopped by hand…), so that an unexpected shutdown can resume it. One row per
-- participant and subject, replaced at each change. Operational information, not configuration.
-- `recovery_reports`: what the recovery found and did at a start after an unexpected shutdown,
-- as compact JSON text the application produces (the store only bounds it), kept until the
-- operator acknowledges it. Both are small and part of every backup (the logical export covers
-- every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE operating_state (
    -- Stable name of the participant (`pipelines`…).
    participant TEXT NOT NULL,
    -- Identifier of the subject within the participant.
    subject TEXT NOT NULL,
    intended TEXT NOT NULL CHECK (intended IN ('running', 'stopped')),
    -- Microseconds since the Unix epoch, UTC.
    updated_at INTEGER NOT NULL,
    PRIMARY KEY (participant, subject)
);

CREATE TABLE recovery_reports (
    id INTEGER NOT NULL PRIMARY KEY,
    -- Microseconds since the Unix epoch, UTC.
    detected_at INTEGER NOT NULL,
    -- The report, compact JSON.
    report TEXT NOT NULL,
    -- When the operator acknowledged it; NULL while it is shown.
    acknowledged_at INTEGER
);

CREATE INDEX recovery_reports_open ON recovery_reports (acknowledged_at, id);
