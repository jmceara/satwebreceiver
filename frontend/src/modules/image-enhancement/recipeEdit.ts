// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Editing a derived version from its sources (task 273): the processing record of a version (task 106: the chain, or the
 * recipe with the steps applied after the combination and the parents) turned into what the Image Enhancement screen is
 * prefilled with. Pure functions: nothing here asks the server anything.
 */
import type {
  CompositeExample,
  CompositeRecipe,
  CompositeSources,
} from "../../api/composite";
import { ROLES, type Recipe, type Sources } from "../../api/composition";
import type { ChainStep } from "../../api/enhancement";
import type { ProcessingEntry } from "../../api/processing";

/** The address parameter that names the version the screen is prefilled from. */
export const EDIT_PARAM = "edit";

/** The operations that may follow the combination of several sources: the map overlay and the legend band (as the server allows). */
export const POST_OPERATIONS: readonly string[] = ["overlay", "annotate"];

/** What the screen is prefilled with. */
export type EditPlan =
  | { readonly kind: "chain"; readonly chain: readonly ChainStep[] }
  | {
      readonly kind: "composition";
      readonly recipe: Recipe;
      readonly post: readonly ChainStep[];
      readonly sources: Sources;
    }
  | {
      readonly kind: "composite";
      readonly recipe: CompositeRecipe;
      readonly post: readonly ChainStep[];
      readonly sources: CompositeSources;
    };

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === "object" && value !== null && !Array.isArray(value);
}

function isStep(value: unknown): value is ChainStep {
  return (
    isObject(value) &&
    typeof value["id"] === "string" &&
    typeof value["version"] === "number" &&
    isObject(value["parameters"])
  );
}

/** The recipe without the steps after the combination, and those steps (empty when it has none). */
function splitPost(
  recipe: Json,
): { readonly rest: Json; readonly post: readonly ChainStep[] } | null {
  const { post, ...rest } = recipe;
  if (post === undefined) return { rest, post: [] };
  if (!Array.isArray(post) || !post.every(isStep)) return null;
  return { rest, post };
}

/**
 * What the record of a version prefills: its chain, or its recipe, the steps after the combination and the file of every
 * role or slot. `null` when the record cannot be read as one of them (a recipe without its parents, an unknown shape).
 */
export function editPlanOf(entry: ProcessingEntry): EditPlan | null {
  if (entry.kind === "chain")
    return entry.chain.length === 0
      ? null
      : { kind: "chain", chain: entry.chain };
  if (!isObject(entry.recipe)) return null;
  const split = splitPost(entry.recipe);
  if (split === null) return null;
  const parentOf = (role: string): string | undefined =>
    entry.parents.find((parent) => parent.role === role)?.id;
  if (entry.kind === "composition") {
    if (!isObject(split.rest["roles"])) return null;
    const ids = ROLES.map(parentOf);
    const [red, green, blue] = ids;
    if (red === undefined || green === undefined || blue === undefined)
      return null;
    return {
      kind: "composition",
      recipe: split.rest as unknown as Recipe,
      post: split.post,
      sources: { red, green, blue },
    };
  }
  if (
    !isObject(split.rest["base"]) ||
    !isObject(split.rest["top"]) ||
    !isObject(split.rest["mode"])
  )
    return null;
  const sources: Record<string, string> = {};
  for (const parent of entry.parents) {
    if (parent.role === undefined || parent.role === "") return null;
    sources[parent.role] = parent.id;
  }
  if (Object.keys(sources).length === 0) return null;
  return {
    kind: "composite",
    recipe: split.rest as unknown as CompositeRecipe,
    post: split.post,
    sources,
  };
}

/**
 * The built-in composite a recorded recipe is (the screen edits the built-in composites only, with their mode): the one of the
 * same name. `null` when none is.
 */
export function compositeExampleOf(
  recipe: CompositeRecipe,
  examples: readonly CompositeExample[],
): CompositeExample | null {
  return (
    examples.find((example) => example.recipe.name === recipe.name) ?? null
  );
}

/** The two source lists name the same files for the same roles or slots. */
export function sameSources(
  a: Readonly<Record<string, string>> | null,
  b: Readonly<Record<string, string>> | null,
): boolean {
  if (a === null || b === null) return false;
  const keys = Object.keys(a);
  return (
    keys.length === Object.keys(b).length &&
    keys.every((key) => a[key] === b[key])
  );
}

/** The field paths of a refusal of the steps after the combination (`post[N]…`), as the chain editor reads them (`chain[N]…`). */
export function postFields<T extends { readonly field: string }>(
  fields: readonly T[],
): T[] {
  return fields
    .filter((field) => field.field.startsWith("post"))
    .map((field) => ({
      ...field,
      field: field.field.replace(/^post/, "chain"),
    }));
}
