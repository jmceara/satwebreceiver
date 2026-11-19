-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0012, antenna alignment log (task 114): the readings the operator records while
-- aligning an antenna, with the azimuth, elevation and skew the operator entered and the signal
-- values read at that moment, each kept with the source that produced it (the spectrum estimate or
-- the decoder metric). Operator data that cannot be rebuilt, so it is part of every backup (the
-- logical export covers every table). The station location is not stored here.
-- Released: never edit; a change is a new migration.

CREATE TABLE alignment_log (
    -- Assigned by the store inside the writing transaction: the largest identifier plus one.
    id INTEGER NOT NULL PRIMARY KEY,
    -- Microseconds since the epoch, UTC.
    recorded_at INTEGER NOT NULL,
    -- The SDR device and the satellite profile the reading was taken with; NULL when not named.
    device TEXT,
    satellite TEXT,
    -- The positions the operator entered, degrees; NULL for a value the operator left out.
    azimuth_deg REAL,
    elevation_deg REAL,
    skew_deg REAL,
    notes TEXT NOT NULL,
    -- The spectrum estimate: SNR and channel power of the band, and the level of the indicator.
    spectrum_snr_db REAL,
    spectrum_channel_power_dbfs REAL,
    spectrum_level TEXT,
    -- The decoder metrics of the running pipeline (estimates of the demodulator).
    decoder_channel_error_rate_percent REAL,
    decoder_signal_level_dbfs REAL
);

CREATE INDEX alignment_log_by_time ON alignment_log (recorded_at);
