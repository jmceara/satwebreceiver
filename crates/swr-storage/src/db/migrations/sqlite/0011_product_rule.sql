-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0011, automatic derived products (task 249): the rule that made a derived version. A
-- derived version made by a rule of automatic enhanced products is listed with the identifier of
-- that rule, so each rule is a product line of its own (the latest images, the animation series,
-- the gallery filter and grouping). NULL for a received product and for a version made by hand.
-- The identifier is only named: a rule removed from the configuration leaves its versions listed.
-- Released: never edit; a change is a new migration.

ALTER TABLE product_index ADD COLUMN rule TEXT;

CREATE INDEX product_index_by_rule ON product_index (rule, product_time);
