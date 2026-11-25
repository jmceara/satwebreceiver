// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The composite resources (task 247): two colour renditions of one scan combined into one picture by a recipe, which is a
 * blend (the top over the base at an opacity), a layer (only the coloured part of the top over the base) or a day/night
 * merge (the base by day, the top by night, through a twilight band of the sun elevation). The built-in recipes, the
 * resolution of a recipe on a scan, the preview (a PNG, not JSON) and the composite that is stored as a derived version with
 * its parents. The shapes are those of `crates/swr-api/src/composite.rs`.
 */
import type { ApiClient, RequestOptions } from './client';
import { isSavedEnhancement, postPicture, type ChainStep, type PreviewResult, type SavedEnhancement } from './enhancement';
import type { FieldProblem } from './types';

/** How the two renditions are combined. */
export const COMPOSITE_MODES = ['blend', 'layer', 'dayNight'] as const;
export type CompositeModeType = (typeof COMPOSITE_MODES)[number];

/** What a layer is keyed on: the transparency of the top, or a colour (with a tolerance) that is left out. */
export type LayerKey =
  | { readonly type: 'alpha' }
  | {
      readonly type: 'colour';
      readonly colour: string;
      readonly tolerance: number;
    };

/** The mode of a recipe: the only part of a recipe the interface edits. */
export type CompositeMode =
  /** The top over the base; `opacity` in hundredths of a percent, 0 to 10 000. */
  | { readonly type: 'blend'; readonly opacity: number }
  | { readonly type: 'layer'; readonly key: LayerKey }
  /** The sun elevations, in tenths of a degree, where the twilight band starts (all night below) and ends (all day above). */
  | {
      readonly type: 'dayNight';
      readonly twilightLow: number;
      readonly twilightHigh: number;
    };

/** One of the two renditions of a recipe: an RGB composition, or one channel through a chain. The interface does not edit it. */
export type CompositePart = Readonly<Record<string, unknown>>;

/** A composite recipe, schema version 1: data, not code. */
export interface CompositeRecipe {
  readonly schema: 1;
  readonly name: string;
  readonly description?: string | undefined;
  /** The picture the top is laid over; the day side of a day/night merge. */
  readonly base: CompositePart;
  /** The picture laid over the base; the night side of a day/night merge. */
  readonly top: CompositePart;
  readonly mode: CompositeMode;
}

/** A built-in recipe: always an example of a visual enhancement, never a calibrated product. */
export interface CompositeExample {
  readonly id: string;
  readonly title: string;
  /** The English note the server gives; it starts by saying it is a visual enhancement, not a calibrated product. */
  readonly note: string;
  readonly example: true;
  /** The channels the example needs. */
  readonly requires: readonly string[];
  /** Who made the tables, curves and gradients the example uses, as the server gives it. */
  readonly credit?: string | null | undefined;
  readonly recipe: CompositeRecipe;
}

export interface CompositeLimits {
  readonly maxNameChars: number;
  readonly maxDescriptionChars: number;
  /** The largest opacity, in hundredths of a percent (10 000 is 100 %). */
  readonly maxOpacity: number;
  /** The lowest and the highest sun elevation of a twilight band, in tenths of a degree. */
  readonly minElevationTenths: number;
  readonly maxElevationTenths: number;
  /** Pixels between two samples of the sun elevation (it is interpolated between them). */
  readonly sunStepPx: number;
  readonly minPreviewSide: number;
  readonly maxPreviewSide: number;
  readonly maxVersions: number;
}

/** `GET /api/v1/image-composites`. */
export interface CompositeCatalog {
  readonly schema: number;
  /** The most the scan times of the sources may differ, in seconds. */
  readonly toleranceSeconds: number;
  readonly modes: readonly CompositeModeType[];
  readonly examples: readonly CompositeExample[];
  readonly limits: CompositeLimits;
}

/** Why a file cannot be a source (a stable code and the English sentence). */
export interface CompositeReason {
  readonly code: string;
  readonly message: string;
}

/** The original a slot was given, with the scan-time offset from the anchor. */
export interface ResolvedProduct {
  readonly id: string;
  readonly satellite: string | null;
  readonly region: string | null;
  readonly channel: string | null;
  readonly status: string;
  readonly time: string;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  /** The scan time of the file minus the anchor's, in milliseconds. */
  readonly offsetMs: number;
}

export type SlotStatus = 'found' | 'missing' | 'refused';

/** What the scan gives one source of the recipe. */
export interface ResolvedSlot {
  /** The label of the slot (`base.red`, `top`): the key of `sources` in a preview or a save. */
  readonly slot: string;
  readonly part: 'base' | 'top';
  /** The role in an RGB rendition; absent for a single channel. */
  readonly role?: 'red' | 'green' | 'blue' | undefined;
  /** The channel the recipe asks for. */
  readonly channel: string;
  readonly status: SlotStatus;
  readonly product?: ResolvedProduct | undefined;
  readonly reason?: CompositeReason | undefined;
}

/** `POST /api/v1/composites/resolve`. */
export interface CompositeResolution {
  readonly anchor: string;
  readonly toleranceSeconds: number;
  /** The recipe that was resolved, every parameter written out. */
  readonly recipe: CompositeRecipe;
  readonly slots: readonly ResolvedSlot[];
  /** Every slot has a file: the preview and the save can be asked for them. */
  readonly complete: boolean;
}

/** The product of each slot, by the label of the slot. */
export type CompositeSources = Readonly<Record<string, string>>;

/** `POST /api/v1/composites`: `201` created, `200` the same recipe on the same files was stored before. */
export interface SavedComposite extends SavedEnhancement {
  readonly kind: 'composite';
}

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const isText = (value: unknown): value is string => typeof value === 'string';
const isInteger = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value);
const isCount = (value: unknown): value is number => isInteger(value) && value >= 0;
const isCountOrNull = (value: unknown): value is number | null => value === null || isCount(value);
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);

const COLOUR = /^#[0-9a-fA-F]{6}$/;

function isLayerKey(value: unknown): value is LayerKey {
  if (!isObject(value)) return false;
  if (value['type'] === 'alpha') return true;
  return value['type'] === 'colour' && isText(value['colour']) && COLOUR.test(value['colour']) && isInteger(value['tolerance']);
}

export function isCompositeMode(value: unknown): value is CompositeMode {
  if (!isObject(value)) return false;
  switch (value['type']) {
    case 'blend':
      return isInteger(value['opacity']);
    case 'layer':
      return isLayerKey(value['key']);
    case 'dayNight':
      return isInteger(value['twilightLow']) && isInteger(value['twilightHigh']);
    default:
      return false;
  }
}

function isPart(value: unknown): value is CompositePart {
  return isObject(value) && (isObject(value['composition']) || isText(value['channel']));
}

export function isCompositeRecipe(value: unknown): value is CompositeRecipe {
  return (
    isObject(value) &&
    value['schema'] === 1 &&
    isText(value['name']) &&
    (value['description'] === undefined || isText(value['description'])) &&
    isPart(value['base']) &&
    isPart(value['top']) &&
    isCompositeMode(value['mode'])
  );
}

function isExample(value: unknown): value is CompositeExample {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['title']) &&
    isText(value['note']) &&
    value['example'] === true &&
    Array.isArray(value['requires']) &&
    value['requires'].every(isText) &&
    (value['credit'] === undefined || isTextOrNull(value['credit'])) &&
    isCompositeRecipe(value['recipe'])
  );
}

function isLimits(value: unknown): value is CompositeLimits {
  return (
    isObject(value) &&
    ['maxNameChars', 'maxDescriptionChars', 'maxOpacity', 'sunStepPx', 'minPreviewSide', 'maxPreviewSide', 'maxVersions'].every((name) =>
      isCount(value[name]),
    ) &&
    isInteger(value['minElevationTenths']) &&
    isInteger(value['maxElevationTenths'])
  );
}

export function isCompositeCatalog(value: unknown): value is CompositeCatalog {
  return (
    isObject(value) &&
    isCount(value['schema']) &&
    isCount(value['toleranceSeconds']) &&
    Array.isArray(value['modes']) &&
    value['modes'].every((mode) => (COMPOSITE_MODES as readonly unknown[]).includes(mode)) &&
    Array.isArray(value['examples']) &&
    value['examples'].every(isExample) &&
    isLimits(value['limits'])
  );
}

function isReason(value: unknown): value is CompositeReason {
  return isObject(value) && isText(value['code']) && isText(value['message']);
}

function isResolvedProduct(value: unknown): value is ResolvedProduct {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isTextOrNull(value['satellite']) &&
    isTextOrNull(value['region']) &&
    isTextOrNull(value['channel']) &&
    isText(value['status']) &&
    isText(value['time']) &&
    isCountOrNull(value['widthPx']) &&
    isCountOrNull(value['heightPx']) &&
    isInteger(value['offsetMs'])
  );
}

function isResolvedSlot(value: unknown): value is ResolvedSlot {
  if (
    !isObject(value) ||
    !isText(value['slot']) ||
    value['slot'] === '' ||
    (value['part'] !== 'base' && value['part'] !== 'top') ||
    !(value['role'] === undefined || value['role'] === 'red' || value['role'] === 'green' || value['role'] === 'blue') ||
    !isText(value['channel'])
  ) {
    return false;
  }
  const { status, product, reason } = value;
  if (status === 'found') return isResolvedProduct(product) && reason === undefined;
  if (status === 'missing' || status === 'refused') return product === undefined && isReason(reason);
  return false;
}

export function isCompositeResolution(value: unknown): value is CompositeResolution {
  return (
    isObject(value) &&
    isText(value['anchor']) &&
    isCount(value['toleranceSeconds']) &&
    isCompositeRecipe(value['recipe']) &&
    Array.isArray(value['slots']) &&
    value['slots'].every(isResolvedSlot) &&
    typeof value['complete'] === 'boolean'
  );
}

export function isSavedComposite(value: unknown): value is SavedComposite {
  return isObject(value) && value['kind'] === 'composite' && isSavedEnhancement(value) && value.version.derivation === 'composite';
}

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;
type Requester = Pick<ApiClient, 'request'>;

/** `GET /api/v1/image-composites`: the modes, the tolerance, the built-in recipes and the limits. */
export function getComposites(client: Requester, options?: Options): Promise<CompositeCatalog> {
  return client.request('/api/v1/image-composites', isCompositeCatalog, options);
}

/** What a resolution starts from: a recipe, or the identifier of a built-in recipe. */
export type CompositeSubject = { readonly recipe: CompositeRecipe } | { readonly recipeId: string };

/**
 * `POST /api/v1/composites/resolve`: for each slot of the recipe the original of the scan of `anchor` to use, or why there is
 * none. Nothing is read from the images and nothing is stored.
 */
export function resolveComposite(client: Requester, subject: CompositeSubject, anchor: string, options?: Options): Promise<CompositeResolution> {
  return client.request('/api/v1/composites/resolve', isCompositeResolution, {
    ...options,
    method: 'POST',
    body: { ...subject, anchor },
  });
}

/**
 * `POST /api/v1/composites/preview`: the picture of the composite, an 8-bit RGB or RGBA PNG of at most `maxSide` pixels. Never
 * throws for a failed request (see `previewEnhancement`): `image.invalid_recipe` (400), `image.composition_mismatch` (409),
 * `image.enhancement_unavailable` (422, a day/night merge on an image with no navigation) and `image.enhancement_busy` (429)
 * come back in the result, with the fields that name the member or the slot at fault.
 */
export function previewComposite(
  recipe: CompositeRecipe,
  sources: CompositeSources,
  maxSide: number,
  signal: AbortSignal,
  fetcher?: typeof fetch,
  post: readonly ChainStep[] = [],
): Promise<PreviewResult> {
  // The steps after the combination (task 273) are sent only when there are some.
  return postPicture('/api/v1/composites/preview', { recipe, sources, maxSide, ...(post.length === 0 ? {} : { post }) }, signal, fetcher);
}

/**
 * `POST /api/v1/composites`: combines the full-size originals and stores the result as a derived version with its parents.
 * `201` created, `200` already stored. `image.invalid_recipe` (400), `image.composition_mismatch` (409),
 * `image.enhancement_unavailable` (422), `image.too_many_versions` (429).
 */
export function saveComposite(
  client: Requester,
  recipe: CompositeRecipe,
  sources: CompositeSources,
  options?: Options,
  post: readonly ChainStep[] = [],
): Promise<SavedComposite> {
  return client.request('/api/v1/composites', isSavedComposite, {
    ...options,
    method: 'POST',
    body: { recipe, sources, ...(post.length === 0 ? {} : { post }) },
    // Two full renditions are made from full originals and the result written: far longer than the default limit.
    timeoutMs: options?.timeoutMs ?? 180_000,
  });
}

/** What the screen needs from the API to make composites. */
export interface CompositeServices {
  readonly getComposites: (options?: { readonly signal?: AbortSignal }) => Promise<CompositeCatalog>;
  readonly resolve: (subject: CompositeSubject, anchor: string, options?: { readonly signal?: AbortSignal }) => Promise<CompositeResolution>;
  /** `post`: the map overlay and the legend band applied after the combination (task 273). */
  readonly saveComposite: (recipe: CompositeRecipe, sources: CompositeSources, post?: readonly ChainStep[]) => Promise<SavedComposite>;
}

// ---- the errors ----------------------------------------------------------------------------------------------------

export const INVALID_RECIPE = 'image.invalid_recipe';
export const MISMATCH = 'image.composition_mismatch';
/** A day/night merge needs the navigation of the image: an image without one cannot be merged. */
export const UNAVAILABLE = 'image.enhancement_unavailable';

/** What the server said is wrong with the controls of the mode. */
export interface ModeProblems {
  readonly opacity: FieldProblem | null;
  /** The key as a whole (`mode.key`): a layer on the transparency of a top that has none, or no key at all. */
  readonly key: FieldProblem | null;
  readonly colour: FieldProblem | null;
  readonly tolerance: FieldProblem | null;
  readonly twilightLow: FieldProblem | null;
  readonly twilightHigh: FieldProblem | null;
  /** The twilight as a whole (low not below high), or anything else about the mode. */
  readonly other: readonly FieldProblem[];
}

export interface CompositeProblems {
  readonly mode: ModeProblems;
  /** `sources.<slot>`: why a file does not belong with the others, by the label of the slot. */
  readonly sources: Readonly<Record<string, FieldProblem>>;
  /** `sources.all` and the like: the renditions do not have the same size. */
  readonly sourcesGeneral: readonly FieldProblem[];
  /** What is wrong inside the renditions (`base...`, `top...`): the interface does not edit them. */
  readonly renditions: readonly FieldProblem[];
  /** The name, the description and anything this screen has no place for. */
  readonly general: readonly FieldProblem[];
}

const NO_MODE_PROBLEMS: ModeProblems = {
  opacity: null,
  key: null,
  colour: null,
  tolerance: null,
  twilightLow: null,
  twilightHigh: null,
  other: [],
};

export const NO_COMPOSITE_PROBLEMS: CompositeProblems = {
  mode: NO_MODE_PROBLEMS,
  sources: {},
  sourcesGeneral: [],
  renditions: [],
  general: [],
};

type Writable<T> = { -readonly [K in keyof T]: T[K] };

/**
 * Sorts the `fields` of an `image.invalid_recipe` or `image.composition_mismatch` answer, so each goes to the control it is
 * about: `mode.opacity`, `mode.key` (and `mode.key.colour`, `mode.key.tolerance`), `mode.twilightLow` and `mode.twilightHigh`;
 * `sources.<slot>` to the slot; a path inside `base` or `top` to the renditions.
 */
export function sortCompositeProblems(code: string, fields: readonly FieldProblem[]): CompositeProblems {
  if (code !== INVALID_RECIPE && code !== MISMATCH) return NO_COMPOSITE_PROBLEMS;
  const mode: Writable<ModeProblems> & { other: FieldProblem[] } = {
    ...NO_MODE_PROBLEMS,
    other: [],
  };
  const sources: Record<string, FieldProblem> = {};
  const sourcesGeneral: FieldProblem[] = [];
  const renditions: FieldProblem[] = [];
  const general: FieldProblem[] = [];
  for (const problem of fields) {
    const { field } = problem;
    if (field.startsWith('sources.')) {
      const slot = field.slice('sources.'.length);
      if (slot === 'all' || slot === '') sourcesGeneral.push(problem);
      else sources[slot] ??= problem;
    } else if (field === 'sources') {
      sourcesGeneral.push(problem);
    } else if (/^(base|top)(?:[.[]|$)/.test(field)) {
      renditions.push(problem);
    } else if (field === 'mode.opacity') {
      mode.opacity ??= problem;
    } else if (field === 'mode.key.colour') {
      mode.colour ??= problem;
    } else if (field === 'mode.key.tolerance') {
      mode.tolerance ??= problem;
    } else if (field === 'mode.key' || field === 'mode.key.type') {
      mode.key ??= problem;
    } else if (field === 'mode.twilightLow') {
      mode.twilightLow ??= problem;
    } else if (field === 'mode.twilightHigh') {
      mode.twilightHigh ??= problem;
    } else if (field === 'mode' || field.startsWith('mode.')) {
      mode.other.push(problem);
    } else {
      general.push(problem);
    }
  }
  return { mode, sources, sourcesGeneral, renditions, general };
}

/** Whether `problems` hold anything about the mode. */
export function modeHasProblems(problems: ModeProblems): boolean {
  return (
    problems.opacity !== null ||
    problems.key !== null ||
    problems.colour !== null ||
    problems.tolerance !== null ||
    problems.twilightLow !== null ||
    problems.twilightHigh !== null ||
    problems.other.length > 0
  );
}
