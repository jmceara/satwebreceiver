-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0017, meaningful product titles (task 270): the name a product is shown under when it
-- has neither a rule nor a channel (an ABI level 2 product, a composite, an animation, a weather
-- graphic). It is derived once, when the product is indexed, from what the software already
-- knows about it, and is for display only: the channel and rule columns keep their meaning. NULL
-- for a product indexed before this migration (it is shown under the label of its product type).
-- Released: never edit; a change is a new migration.

ALTER TABLE product_index ADD COLUMN title TEXT;
