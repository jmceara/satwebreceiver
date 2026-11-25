-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0019, the link quality summary of a reception (task 310): a protocol plugin that
-- measures its link (carrier lock, offset, frame counts, error rate) leaves a summary of the pass
-- as JSON text, written with the statistics. The shape belongs to the plugin and carries its own
-- version; the table stores it as is. NULL when the pipeline measures no link, and for every
-- reception recorded before this migration (unavailable, never zero).
-- Released: never edit; a change is a new migration.

ALTER TABLE receptions ADD COLUMN link_summary TEXT;
