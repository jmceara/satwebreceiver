-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0014, receiver setting changes of a reception (task 262, ADR-029): the gain, the AGC
-- and the Bias-T applied to the device while a reception of the history was open, each change
-- with its time, the value before and the value after (compact JSON in the form of the SDR
-- status). The values in effect when the reception opened are the first rows, with no previous
-- value. `actor` is who made the change; NULL until authentication exists. Part of the reception
-- history, so part of every backup (the logical export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE reception_setting_changes (
    -- The reception of the history (`receptions.id`).
    reception TEXT NOT NULL,
    -- Order of the change within the reception, from 1; assigned inside the writing transaction.
    seq INTEGER NOT NULL,
    -- Microseconds since the epoch, UTC.
    changed_at INTEGER NOT NULL,
    -- `gain`, `agc` or `biasTee`.
    setting TEXT NOT NULL,
    -- The value before; NULL for the value in effect when the reception opened.
    previous TEXT,
    -- The value applied.
    value TEXT NOT NULL,
    -- Who made the change; NULL when not known.
    actor TEXT,
    PRIMARY KEY (reception, seq)
);

CREATE INDEX reception_setting_changes_by_time ON reception_setting_changes (changed_at);
