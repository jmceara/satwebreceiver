-- SPDX-License-Identifier: GPL-3.0-or-later
-- Migration 0010, processing history (task 106): how every derived version was made. One row per
-- derived version with the chain (operations with their versions and parameters) or the recipe
-- that produced it, when, and by which software version; one row per parent and role, so a
-- composition keeps all of its originals. The rows go with the derived version (its reference is
-- removed); a parent is only named, so the lineage of a version whose original was removed by the
-- retention can still be read. Operational data that cannot be rebuilt from the files, so it is part
-- of every backup (the logical export covers every table).
-- Released: never edit; a change is a new migration.

CREATE TABLE processing_history (
    derived_id TEXT NOT NULL PRIMARY KEY REFERENCES stored_files (id) ON DELETE CASCADE,
    -- chain, composition or composite.
    kind TEXT NOT NULL,
    -- JSON array of steps {id, version, parameters}; the empty array for a version made by a recipe.
    chain TEXT NOT NULL,
    -- The recipe of a composition or composite as JSON; NULL for a chain version.
    recipe TEXT,
    -- Microseconds since the epoch, UTC.
    created_at INTEGER NOT NULL,
    software_version TEXT NOT NULL
);

CREATE TABLE processing_parents (
    derived_id TEXT NOT NULL REFERENCES processing_history (derived_id) ON DELETE CASCADE,
    -- Position among the parents, from 0.
    position INTEGER NOT NULL CHECK (position >= 0),
    -- The identifier of the original; not a foreign key (see above).
    parent_id TEXT NOT NULL,
    -- The role of the parent in a composition (red, green, blue) or the slot of a composite;
    -- empty for a chain version.
    role TEXT NOT NULL,
    PRIMARY KEY (derived_id, position)
);

CREATE INDEX processing_parents_by_parent ON processing_parents (parent_id);
