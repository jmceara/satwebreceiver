// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from "vitest";

import type { CompositeExample, CompositeRecipe } from "../../api/composite";
import type { ProcessingEntry } from "../../api/processing";
import {
  compositeExampleOf,
  editPlanOf,
  postFields,
  sameSources,
} from "./recipeEdit";

const RED = "a2".repeat(16);
const GREEN = "ad".repeat(16);
const OVERLAY = {
  id: "overlay",
  version: 1,
  parameters: { borders: true, states: false, grid: false, gridStep: 10 },
};
const FALSE_COLOUR = {
  schema: 1,
  name: "False colour (FC)",
  roles: {
    red: { channel: "2" },
    green: { channel: "13" },
    blue: { channel: "13" },
  },
  merge: { kind: "lookup2d", table: "wxstar", curve: "wxstar" },
  finish: [],
};

function entry(changes: Partial<ProcessingEntry>): ProcessingEntry {
  return {
    id: "ee".repeat(16),
    kind: "chain",
    chain: [],
    createdAt: "2026-11-25T10:00:00Z",
    softwareVersion: "0.3.0",
    parents: [{ id: RED, available: true }],
    reapplicable: true,
    ...changes,
  };
}

describe("the recipe of a stored version read for the editor (task 273)", () => {
  it("reads a chain as it was recorded", () => {
    const chain = [{ id: "invert", version: 1, parameters: {} }];
    expect(editPlanOf(entry({ chain }))).toEqual({ kind: "chain", chain });
    // A chain with no step is not one the editor can be filled from.
    expect(editPlanOf(entry({ chain: [] }))).toBeNull();
  });

  it("splits the steps after the combination from the recipe of a composition and keeps the file of each role", () => {
    const plan = editPlanOf(
      entry({
        kind: "composition",
        recipe: { ...FALSE_COLOUR, post: [OVERLAY] },
        parents: [
          { role: "red", id: RED, available: true },
          { role: "green", id: GREEN, available: true },
          { role: "blue", id: GREEN, available: true },
        ],
      }),
    );
    expect(plan).toEqual({
      kind: "composition",
      recipe: FALSE_COLOUR,
      post: [OVERLAY],
      sources: { red: RED, green: GREEN, blue: GREEN },
    });
  });

  it("reads a recipe without steps after the combination as an empty list, and refuses one without its parents", () => {
    const parents = (["red", "green", "blue"] as const).map((role) => ({
      role,
      id: RED,
      available: true,
    }));
    expect(
      editPlanOf(entry({ kind: "composition", recipe: FALSE_COLOUR, parents })),
    ).toMatchObject({ post: [] });
    expect(
      editPlanOf(
        entry({
          kind: "composition",
          recipe: FALSE_COLOUR,
          parents: parents.slice(0, 2),
        }),
      ),
    ).toBeNull();
    expect(
      editPlanOf(
        entry({
          kind: "composition",
          recipe: { ...FALSE_COLOUR, post: "not a chain" },
          parents,
        }),
      ),
    ).toBeNull();
    expect(
      editPlanOf(entry({ kind: "composition", recipe: undefined, parents })),
    ).toBeNull();
  });

  it("keeps the file of each slot of a composite and finds the built-in composite by its name", () => {
    const recipe = {
      schema: 1,
      name: "Blend",
      base: { composition: {} },
      top: { channel: "15" },
      mode: { kind: "blend", opacity: 5500 },
    };
    const plan = editPlanOf(
      entry({
        kind: "composite",
        recipe: { ...recipe, post: [OVERLAY] },
        parents: [
          { role: "base.red", id: RED, available: true },
          { role: "top", id: GREEN, available: true },
        ],
      }),
    );
    expect(plan).toEqual({
      kind: "composite",
      recipe,
      post: [OVERLAY],
      sources: { "base.red": RED, top: GREEN },
    });
    const example = {
      id: "fc-ir-cold-tops-blend",
      recipe: { ...recipe, mode: { kind: "blend", opacity: 1000 } },
    } as unknown as CompositeExample;
    expect(
      compositeExampleOf(recipe as unknown as CompositeRecipe, [example]),
    ).toBe(example);
    expect(
      compositeExampleOf(
        { ...recipe, name: "Other" } as unknown as CompositeRecipe,
        [example],
      ),
    ).toBeNull();
  });

  it("turns a refusal of the steps after the combination into the paths of the chain editor", () => {
    const fields = [
      {
        field: "post[0].parameters.gridStep",
        code: "image.invalid_chain",
        message: "m",
      },
      { field: "roles.red.channel", code: "channel", message: "m" },
    ];
    expect(postFields(fields)).toEqual([
      {
        field: "chain[0].parameters.gridStep",
        code: "image.invalid_chain",
        message: "m",
      },
    ]);
  });

  it("compares two lists of sources", () => {
    expect(sameSources({ red: RED }, { red: RED })).toBe(true);
    expect(sameSources({ red: RED }, { red: GREEN })).toBe(false);
    expect(sameSources({ red: RED }, null)).toBe(false);
  });
});
