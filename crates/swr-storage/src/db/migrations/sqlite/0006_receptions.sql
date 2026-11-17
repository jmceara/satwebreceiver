-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0006, reception history (task 170): one row for each run of a pipeline that reached
-- the Running state. The history cannot be rebuilt from the files (ADR-006), so the table is part
-- of every backup: the logical export covers every table.
-- A NULL statistic is "unavailable": the pipeline did not provide it, and it is never read as 0.
-- Released: never edit; a change is a new migration.

CREATE TABLE receptions (
    -- Opaque identifier given by the composition root when the run is built; the stored files of
    -- the run carry it in stored_files.reception.
    id TEXT NOT NULL PRIMARY KEY,
    -- The pipeline instance (its name in the configuration).
    instance TEXT NOT NULL,
    -- Microseconds since the epoch, UTC.
    started_at INTEGER NOT NULL,
    -- The end of the run. NULL while it runs, and for an interrupted run that never wrote a
    -- checkpoint (the end is then unknown, not invented).
    ended_at INTEGER,
    -- NULL while the run is in progress.
    end_reason TEXT CHECK (end_reason IN ('stopped', 'error', 'interrupted')),
    -- A safe message for an error end.
    end_detail TEXT,
    -- 1 when ended_at is the last checkpoint of an interrupted run, not a measured end.
    end_is_checkpoint INTEGER NOT NULL DEFAULT 0 CHECK (end_is_checkpoint IN (0, 1)),
    last_checkpoint_at INTEGER,
    satellite TEXT,
    satellite_version INTEGER,
    plugin TEXT NOT NULL,
    plugin_version TEXT,
    pipeline TEXT NOT NULL,
    pipeline_version TEXT,
    -- 'device' for a receiver, 'playback' for an IQ file.
    source_kind TEXT NOT NULL CHECK (source_kind IN ('device', 'playback')),
    source_id TEXT NOT NULL,
    source_model TEXT,
    source_serial TEXT,
    frequency_hz INTEGER,
    sample_rate_hz INTEGER,
    packets_received INTEGER,
    packets_lost INTEGER,
    decoding_errors INTEGER,
    files_reconstructed INTEGER,
    images_received INTEGER,
    sample_loss INTEGER,
    buffer_overruns INTEGER,
    -- The indicator the quality summary is about (for example 'mer_db'), or NULL for none.
    quality_indicator TEXT,
    quality_samples INTEGER,
    quality_min REAL,
    quality_avg REAL,
    quality_max REAL
);

CREATE INDEX receptions_by_start ON receptions (started_at);
CREATE INDEX receptions_by_satellite ON receptions (satellite, started_at);
CREATE INDEX stored_files_by_reception ON stored_files (reception);
