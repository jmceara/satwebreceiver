-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0013, gain of an alignment entry (task 260): the receiver gain the device reported as
-- applied when the entry was recorded, as compact JSON in the form of the SDR status
-- (`{"overallDb"}`, `{"stages": [...]}` or `{"preset", "index"}`). NULL when the device was not
-- named, not open or not configured; entries recorded before this migration keep NULL.
-- Released: never edit; a change is a new migration.

ALTER TABLE alignment_log ADD COLUMN gain TEXT;
