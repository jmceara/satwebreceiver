-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0018, the predicted pass of a gated reception (task 303): a reception that the pass
-- gate started records the pass it was started for, as predicted from the orbital elements: the
-- rise (acquisition of signal), the set (loss of signal) and the maximum elevation in degrees.
-- They are estimates, not measurements. NULL for a reception that was not started by the gate,
-- and for every reception recorded before this migration.
-- Released: never edit; a change is a new migration.

ALTER TABLE receptions ADD COLUMN pass_aos_at INTEGER;
ALTER TABLE receptions ADD COLUMN pass_los_at INTEGER;
ALTER TABLE receptions ADD COLUMN pass_max_elevation_deg REAL;
