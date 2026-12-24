// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The RGB composition of the Image Enhancement screen (task 104): pure functions that turn what the operator edits
 * into the recipe the API reads, a recipe into what the editor holds, and the errors of the server into the role or the
 * step they belong to. Nothing here asks the server anything.
 */
import {
  chainOf,
  ROLES,
  type Recipe,
  type RecipeMerge,
  type RecipeRole,
  type Reason,
  type Resolution,
  type ResolvedRole,
  type Role,
  type ScanSibling,
  type Sources,
} from '../../api/composition';
import type { OperationInfo } from '../../api/enhancement';
import type { FieldProblem } from '../../api/types';
import { chainBody, stepsFromChain, type EditorStep } from './chain';

/** The operations a role may apply to its channel alone: each maps a sample by the same table whatever the other channels hold. */
export const ROLE_OPERATIONS: readonly string[] = ['invert', 'levels', 'gamma', 'stretch', 'lut'];
/** The operations of the final chain: those of a role, and the geometry (it moves the three channels the same way). */
export const FINISH_OPERATIONS: readonly string[] = [...ROLE_OPERATIONS.filter((id) => id !== 'stretch'), 'crop', 'rotate', 'flip'];

/** The operations the server knows among `allowed`, in the order the server lists them. */
export function allowedOperations(operations: readonly OperationInfo[], allowed: readonly string[]): OperationInfo[] {
  return operations.filter((operation) => allowed.includes(operation.id));
}

/** Where the recipe in the editor came from. */
export type Origin =
  | { readonly kind: 'custom' }
  | { readonly kind: 'example'; readonly id: string }
  | { readonly kind: 'saved'; readonly id: string };

export interface RoleDraft {
  /** The channel the role is made from; empty until it is chosen. */
  readonly channel: string;
  readonly steps: readonly EditorStep[];
}

/** What the operator edits: a recipe, with steps that carry a key while the list is edited. */
export interface Draft {
  readonly origin: Origin;
  readonly name: string;
  readonly description: string;
  readonly roles: Readonly<Record<Role, RoleDraft>>;
  /** The merge of the recipe loaded, kept as it is (the editor does not change it). */
  readonly merge?: RecipeMerge | undefined;
  readonly finish: readonly EditorStep[];
}

export const EMPTY_DRAFT: Draft = {
  origin: { kind: 'custom' },
  name: '',
  description: '',
  roles: { red: { channel: '', steps: [] }, green: { channel: '', steps: [] }, blue: { channel: '', steps: [] } },
  finish: [],
};

/** The name a composition is stored under when the operator gave none (the server requires a name). */
export const UNNAMED = 'Custom composition';

/** The recipe the API reads. A chain that is empty is left out; so is a description that is blank. */
export function recipeBody(draft: Draft, operations: readonly OperationInfo[], fallbackName: string = UNNAMED): Recipe {
  const role = (name: Role): RecipeRole => {
    const { channel, steps } = draft.roles[name];
    const chain = chainBody(steps, operations);
    return chain.length === 0 ? { channel } : { channel, chain };
  };
  const finish = chainBody(draft.finish, operations);
  const lookup = draft.merge !== undefined && draft.merge.kind !== 'difference';
  const name = draft.name.trim();
  const description = draft.description.trim();
  return {
    schema: 1,
    name: name === '' ? fallbackName : name,
    ...(description === '' ? {} : { description }),
    // A lookup reads two sources: `blue` is not read and repeats the channel of `green`. A difference reads all three.
    roles: { red: role('red'), green: role('green'), blue: lookup ? { channel: draft.roles.green.channel } : role('blue') },
    ...(draft.merge === undefined ? {} : { merge: draft.merge }),
    ...(finish.length === 0 ? {} : { finish }),
  };
}

/** The recipe that only says which channel feeds each role: what finding the files of a scan needs. */
export function scanRecipe(channels: Readonly<Record<Role, string>>): Recipe {
  return {
    schema: 1,
    name: 'scan',
    roles: { red: { channel: channels.red }, green: { channel: channels.green }, blue: { channel: channels.blue } },
  };
}

/** What loading a recipe into the editor gave. */
export interface LoadedDraft {
  readonly draft: Draft;
  /** Steps whose operation this server does not know: left out, and counted so the screen says so. */
  readonly skipped: number;
  /** Keys used: the next key is `firstKey + used`. */
  readonly used: number;
}

/** How many steps a recipe has in all its chains: the keys {@link draftFromRecipe} uses. */
export function stepCount(recipe: Recipe): number {
  return ROLES.reduce((sum, role) => sum + (recipe.roles[role].chain?.length ?? 0), recipe.finish?.length ?? 0);
}

/** The editor state of a recipe. */
export function draftFromRecipe(recipe: Recipe, origin: Origin, operations: readonly OperationInfo[], firstKey: number): LoadedDraft {
  let key = firstKey;
  let skipped = 0;
  const load = (steps: Parameters<typeof chainOf>[0]): EditorStep[] => {
    const chain = chainOf(steps);
    const loaded = stepsFromChain(chain, operations, key);
    key += chain.length;
    skipped += loaded.skipped;
    return loaded.steps;
  };
  const roles = {
    red: { channel: recipe.roles.red.channel, steps: load(recipe.roles.red.chain) },
    green: { channel: recipe.roles.green.channel, steps: load(recipe.roles.green.chain) },
    blue: { channel: recipe.roles.blue.channel, steps: load(recipe.roles.blue.chain) },
  };
  const finish = load(recipe.finish);
  return {
    draft: { origin, name: recipe.name, description: recipe.description ?? '', roles, merge: recipe.merge, finish },
    skipped,
    used: key - firstKey,
  };
}

/** The channels of the three roles, once every role has one. */
export function channelsOf(draft: Draft): Record<Role, string> | null {
  const { red, green, blue } = draft.roles;
  return red.channel === '' || green.channel === '' || blue.channel === '' ? null : { red: red.channel, green: green.channel, blue: blue.channel };
}

/** The file of every role, when the scan gives one to each. */
export function sourcesOf(resolution: Resolution | null): Sources | null {
  if (resolution === null || !resolution.complete) return null;
  const found = (role: Role): string | null => {
    const entry = resolution.roles.find((candidate) => candidate.role === role);
    return entry?.status === 'found' && entry.product !== undefined ? entry.product.id : null;
  };
  const red = found('red');
  const green = found('green');
  const blue = found('blue');
  return red === null || green === null || blue === null ? null : { red, green, blue };
}

/** The answer for `role`, if the resolution has one. */
export function resolvedRole(resolution: Resolution | null, role: Role): ResolvedRole | null {
  return resolution?.roles.find((candidate) => candidate.role === role) ?? null;
}

/** The siblings that can be chosen for a role, by channel. */
export function siblingOfChannel(siblings: readonly ScanSibling[], channel: string): ScanSibling | null {
  return siblings.find((sibling) => sibling.channel === channel) ?? null;
}

// ---- infrared channels --------------------------------------------------------------------------------------------

/** Whether the raw counts of `channel` are inverted (the infrared bands 7 to 16 of the ABI: the highest count is the coldest). */
export function isInfrared(channel: string): boolean {
  const number = /^\d+$/.test(channel) ? Number(channel) : Number.NaN;
  return number >= 7 && number <= 16;
}

// ---- the identifier of a saved recipe ------------------------------------------------------------------------------

/** The most characters of the identifier of a saved recipe the server reads. */
export const MAX_ID = 48;

/** An identifier for a recipe name: lower case letters, digits and single dashes, at most `max` characters; empty when the name has none. */
export function recipeIdFromName(name: string, max: number = MAX_ID): string {
  const plain = name
    .normalize('NFD')
    .replace(/[̀-ͯ]/g, '')
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+/, '');
  return plain.slice(0, max).replace(/-+$/, '');
}

// ---- the problems the server names --------------------------------------------------------------------------------

/** The problems of an answer sorted by the role or the stage they belong to. */
export interface RoleProblems {
  /** The channel of the role. */
  readonly channel: FieldProblem | null;
  /** The sources the server refused for the role (a mismatch of the scan). */
  readonly source: FieldProblem | null;
  /** Problems of the chain of the role, as `chain[...]` paths of the chain editor. */
  readonly chain: readonly FieldProblem[];
  /** Anything else about the role. */
  readonly other: readonly FieldProblem[];
}

export interface CompositionProblems {
  readonly roles: Readonly<Record<Role, RoleProblems>>;
  /** Problems of the final chain, as `chain[...]` paths of the chain editor. */
  readonly finish: readonly FieldProblem[];
  /** The name, the description, the recipe as a whole and anything this screen has no place for. */
  readonly general: readonly FieldProblem[];
}

const NONE: RoleProblems = { channel: null, source: null, chain: [], other: [] };

export const NO_COMPOSITION_PROBLEMS: CompositionProblems = {
  roles: { red: NONE, green: NONE, blue: NONE },
  finish: [],
  general: [],
};

const isRoleName = (value: string | undefined): value is Role => value === 'red' || value === 'green' || value === 'blue';

const ROLE_PATH = /^roles\.(red|green|blue)(?:\.(channel)|\.chain((?:\[.*)?))?$/;
const SOURCE_PATH = /^sources\.(red|green|blue)$/;
const FINISH_PATH = /^finish((?:\[.*)?)$/;

/**
 * Sorts the `fields` of an `image.invalid_recipe` or `image.composition_mismatch` answer. A field inside a chain is
 * rewritten as the path the chain editor reads (`roles.red.chain[1].parameters.gamma` is `chain[1].parameters.gamma`,
 * `finish[0]` is `chain[0]`), so the editor of that stage shows it next to its step and parameter.
 */
export function sortCompositionProblems(code: string, fields: readonly FieldProblem[]): CompositionProblems {
  if (code !== 'image.invalid_recipe' && code !== 'image.composition_mismatch') return NO_COMPOSITION_PROBLEMS;
  const roles: Record<Role, { channel: FieldProblem | null; source: FieldProblem | null; chain: FieldProblem[]; other: FieldProblem[] }> = {
    red: { channel: null, source: null, chain: [], other: [] },
    green: { channel: null, source: null, chain: [], other: [] },
    blue: { channel: null, source: null, chain: [], other: [] },
  };
  const finish: FieldProblem[] = [];
  const general: FieldProblem[] = [];
  for (const problem of fields) {
    const source = SOURCE_PATH.exec(problem.field);
    if (source !== null && isRoleName(source[1])) {
      roles[source[1]].source ??= problem;
      continue;
    }
    const role = ROLE_PATH.exec(problem.field);
    if (role !== null && isRoleName(role[1])) {
      if (role[2] === 'channel') roles[role[1]].channel ??= problem;
      else if (role[3] !== undefined) roles[role[1]].chain.push({ ...problem, field: `chain${role[3]}` });
      else roles[role[1]].other.push(problem);
      continue;
    }
    const tail = FINISH_PATH.exec(problem.field);
    if (tail !== null) {
      finish.push({ ...problem, field: `chain${tail[1] ?? ''}` });
      continue;
    }
    // A path inside a role that the patterns above do not know (`roles.red`, `roles.red.other`): the role, not the recipe.
    const inside = /^roles\.(red|green|blue)\b/.exec(problem.field);
    if (inside !== null && isRoleName(inside[1])) {
      roles[inside[1]].other.push(problem);
      continue;
    }
    general.push(problem);
  }
  return { roles, finish, general };
}

/** Whether `problems` hold anything about `role`. */
export function roleHasProblems(problems: CompositionProblems, role: Role): boolean {
  const found = problems.roles[role];
  return found.channel !== null || found.source !== null || found.chain.length > 0 || found.other.length > 0;
}

// ---- the reasons a file is not a source ----------------------------------------------------------------------------

/** The reasons the server names, by the codes of its answers. */
export const REASON_CODES = [
  'source_missing',
  'source_duplicate',
  'source_derived',
  'source_incomplete',
  'channel_missing',
  'satellite_unknown',
  'satellite_different',
  'region_unknown',
  'region_different',
  'time_apart',
  'channel_wrong',
  'shape_different',
  'source_changed',
] as const;
export type ReasonCode = (typeof REASON_CODES)[number];

/** Other spellings of the same reasons (the contract has been described with them); each reads as the code it stands for. */
const REASON_ALIASES: Readonly<Record<string, ReasonCode>> = {
  missing_source: 'source_missing',
  duplicate_source: 'source_duplicate',
  derived: 'source_derived',
  incomplete: 'source_incomplete',
  missing_channel: 'channel_missing',
  unknown_satellite: 'satellite_unknown',
  different_satellite: 'satellite_different',
  unknown_region: 'region_unknown',
  different_region: 'region_different',
  wrong_channel: 'channel_wrong',
};

/** The known code of a reason, or `null` for one this screen has no text for (the server's sentence is shown then). */
export function reasonCode(reason: Pick<Reason, 'code'>): ReasonCode | null {
  const code = reason.code;
  if ((REASON_CODES as readonly string[]).includes(code)) return code as ReasonCode;
  return REASON_ALIASES[code] ?? null;
}

/** The codes of the recipe rules the screen has a text for. */
export const RECIPE_PROBLEM_CODES = [
  'shape',
  'missing',
  'unknown_member',
  'schema',
  'name',
  'description',
  'channel',
  'too_many_steps',
  'unknown_operation',
  'unknown_version',
  'parameter',
  'invalid_combination',
  'empty_result',
  'colour_operation',
  'geometry_in_role_chain',
  'operation_not_composable',
  'no_calibration',
  'unit_mismatch',
  'invalid_table',
  'id',
  'too_large',
  'step',
] as const;
export type RecipeProblemCode = (typeof RECIPE_PROBLEM_CODES)[number];

export function recipeProblemCode(problem: Pick<FieldProblem, 'code'>): RecipeProblemCode | null {
  return (RECIPE_PROBLEM_CODES as readonly string[]).includes(problem.code) ? (problem.code as RecipeProblemCode) : null;
}

/** The time offset of a file from the anchor, as `+3 s`, `-1 s` or `0 s`, in whole seconds (rounded toward zero). */
export function offsetSeconds(offsetMs: number): number {
  // `+ 0` turns the -0 of a small negative offset into 0.
  return Math.trunc(offsetMs / 1000) + 0;
}
