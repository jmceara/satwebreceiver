-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0021, reduced-fidelity archival (task 224, ADR-021 item 4): an image original may be
-- replaced, irreversibly, by a version of lower resolution and/or JPEG quality. The stored-file
-- reference keeps what was replaced: a JSON object with the parameters of the action, the size,
-- the dimensions, the checksum and the reception status the original had, and the time. NULL for a
-- file that was never reduced. The index status `reduced` needs no schema change (the status
-- column is an open set, migration 0003).
-- Released: never edit; a change is a new migration.

ALTER TABLE stored_files ADD COLUMN reduction TEXT;

-- A file a reduction looked at and left as received (the reduced version was not smaller by enough,
-- or the file is not one the reduction takes): when, why, and the key of the parameters it was
-- looked at under (a change of the parameters makes the file eligible again).
ALTER TABLE stored_files ADD COLUMN reduction_skipped_at INTEGER;
ALTER TABLE stored_files ADD COLUMN reduction_skipped TEXT;
ALTER TABLE stored_files ADD COLUMN reduction_skipped_key TEXT;
