// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The RGB composition resources (task 104): the recipes (built-in examples and the ones the operator saved), the originals
 * of the same scan as a product, the resolution of a recipe on a scan, the preview (a PNG, not JSON), the composition
 * that is stored as a derived version with its three parents, and the library of saved recipes. The shapes are those of
 * `crates/swr-api/src/compose.rs`.
 */
import type { ApiClient, RequestOptions } from './client';
import {
  isSavedEnhancement,
  postPicture,
  type ChainStep,
  type ParameterValue,
  type PreviewResult,
  type SavedEnhancement,
} from './enhancement';

/** The three inputs of a composition, in the order of the result. */
export type Role = 'red' | 'green' | 'blue';
export const ROLES: readonly Role[] = ['red', 'green', 'blue'];

/** A step of a recipe: `version` and `parameters` may be left out in what a person writes; the server writes both. */
export interface RecipeStep {
  readonly id: string;
  readonly version?: number | undefined;
  readonly parameters?: Readonly<Record<string, ParameterValue>> | undefined;
}

/** What a role takes: the channel it is made from and the operations applied to that channel alone. */
export interface RecipeRole {
  readonly channel: string;
  readonly chain?: readonly RecipeStep[] | undefined;
}

/** A recipe, schema version 1: data, not code. */
export interface Recipe {
  readonly schema: 1;
  readonly name: string;
  readonly description?: string | undefined;
  readonly roles: Readonly<Record<Role, RecipeRole>>;
  /** How the sources become the picture: absent for RGB, a two-dimensional lookup (red = rows, green = columns; blue repeats green and is not read) or differences of the three sources. */
  readonly merge?: RecipeMerge | undefined;
  /** Applied after the merge, to the three colour channels. */
  readonly finish?: readonly RecipeStep[] | undefined;
}

/** The enhanced infrared colours a `geocolor` merge lays over its picture (task 381): from a gradient in kelvin or by level. */
export interface RecipeFusion {
  readonly gradient?: string | undefined;
  readonly colours?: string | undefined;
  /** Percent, 0 to 100. */
  readonly strength?: number | undefined;
}

/**
 * A two-dimensional lookup merge (the false colour of Goestools), or the same with the land in the colour of the season
 * (`geocolor`, task 381). The editor keeps the merge of the recipe it loaded and does not change it.
 */
export interface LookupMerge {
  readonly kind: 'lookup2d' | 'geocolor';
  /** A built-in or imported table. */
  readonly table: string;
  /** The remap curve of the rows, when there is one. */
  readonly curve?: string | null | undefined;
  /** The remap curve of the columns (the Himawari-9 tables, task 380), when there is one. */
  readonly columnCurve?: string | null | undefined;
  /** `geocolor`: how much of the land colour is used, percent. */
  readonly strength?: number | undefined;
  /** `geocolor`: the infrared colours over it, when there are any. */
  readonly fusion?: RecipeFusion | null | undefined;
}

/** A colour of a `difference` merge: `plus - minus`, stretched from `from` to `to` (thousandths of the unit of the sources). */
export interface DifferenceTerm {
  readonly plus: Role;
  /** Absent or null: the source `plus` alone. */
  readonly minus?: Role | null | undefined;
  readonly from: number;
  readonly to: number;
}

/** Each colour is a difference of two sources in their physical unit (task 253). The three roles are read and carry no chain. */
export interface DifferenceMerge {
  readonly kind: 'difference';
  readonly terms: Readonly<Record<Role, DifferenceTerm>>;
}

export type RecipeMerge = LookupMerge | DifferenceMerge;

/** A built-in recipe: always an example, never a calibrated product. */
export interface ExampleRecipe {
  readonly id: string;
  readonly title: string;
  /** The English note the server gives; it starts by saying it is an example. */
  readonly note: string;
  readonly example: true;
  /** The channels the example needs. */
  readonly requires: readonly string[];
  /** Who made the tables or curves the example uses, as the server gives it. */
  readonly credit?: string | null | undefined;
  readonly recipe: Recipe;
}

/** A recipe the operator saved. */
export interface SavedRecipe {
  readonly id: string;
  readonly name: string;
  readonly description: string | null;
  readonly example: false;
  readonly createdAt: string;
  readonly updatedAt: string;
  readonly recipe: Recipe;
}

export interface CompositionLimits {
  readonly maxRecipes: number;
  readonly maxRecipeBytes: number;
  readonly maxIdChars: number;
  readonly maxNameChars: number;
  readonly maxDescriptionChars: number;
  readonly maxChannelChars: number;
  /** Most steps of a chain (each role has one, and the finish chain). */
  readonly maxSteps: number;
  readonly minPreviewSide: number;
  readonly maxPreviewSide: number;
  readonly maxVersions: number;
}

/** `GET /api/v1/image-compositions`. */
export interface CompositionCatalog {
  readonly roles: readonly Role[];
  readonly schema: number;
  /** The most the scan times of the three sources may differ, in seconds. */
  readonly toleranceSeconds: number;
  readonly examples: readonly ExampleRecipe[];
  readonly recipes: readonly SavedRecipe[];
  readonly limits: CompositionLimits;
}

/** An original of a scan, as the composition screen needs it. */
export interface ScanProduct {
  readonly id: string;
  readonly satellite: string | null;
  readonly region: string | null;
  readonly channel: string | null;
  readonly status: string;
  readonly time: string;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  readonly bitDepth: number | null;
  readonly sizeBytes: number;
}

/** Why a file cannot be a source (a stable code and the English sentence). */
export interface Reason {
  readonly code: string;
  readonly message: string;
}

/** An original of the same scan as the anchor. */
export interface ScanSibling extends ScanProduct {
  /** The scan time of the file minus the anchor's, in milliseconds. */
  readonly offsetMs: number;
  readonly usable: boolean;
  /** Not complete, but every missing part is known: a composition carries them and is stored incomplete (ADR-037). */
  readonly coverageKnown?: boolean;
  readonly reason: Reason | null;
  /** The file is the anchor itself. */
  readonly anchor: boolean;
}

/** `GET /api/v1/products/{id}/scan-siblings`: one original per channel. */
export interface ScanSiblings {
  readonly anchor: ScanProduct;
  readonly toleranceSeconds: number;
  readonly items: readonly ScanSibling[];
}

export type RoleStatus = 'found' | 'missing' | 'refused';

/** What the scan gives a role. */
export interface ResolvedRole {
  readonly role: Role;
  /** The channel the recipe asks for the role. */
  readonly channel: string;
  readonly status: RoleStatus;
  readonly product?: (ScanProduct & { readonly offsetMs: number }) | undefined;
  readonly reason?: Reason | undefined;
}

/** `POST /api/v1/compositions/resolve`. */
export interface Resolution {
  readonly anchor: ScanProduct;
  readonly toleranceSeconds: number;
  readonly recipe: Recipe;
  readonly roles: readonly ResolvedRole[];
  /** Every role has a file: the preview and the save can be asked for them. */
  readonly complete: boolean;
}

/** The product of each role, by identifier. */
export type Sources = Readonly<Record<Role, string>>;

/** `POST /api/v1/compositions`: `201` created, `200` the same recipe on the same files was stored before. */
export interface SavedComposition extends SavedEnhancement {
  readonly kind: 'composition';
  /** The grid the sources were brought to, before the finish chain. */
  readonly gridWidthPx: number;
  readonly gridHeightPx: number;
}

/** `PUT /api/v1/composition-recipes/{id}`: `201` new, `200` replaced. */
export interface PutRecipeResult {
  readonly created: boolean;
  readonly recipe: SavedRecipe;
}

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const isText = (value: unknown): value is string => typeof value === 'string';
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && value >= 0;
const isInteger = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value);
const isCountOrNull = (value: unknown): value is number | null => value === null || isCount(value);
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);

export function isRole(value: unknown): value is Role {
  return value === 'red' || value === 'green' || value === 'blue';
}

function isRecipeStep(value: unknown): value is RecipeStep {
  return (
    isObject(value) &&
    isText(value['id']) &&
    (value['version'] === undefined || isCount(value['version'])) &&
    (value['parameters'] === undefined ||
      (isObject(value['parameters']) && Object.values(value['parameters']).every((v) => ['number', 'boolean', 'string'].includes(typeof v))))
  );
}

const isSteps = (value: unknown): boolean => value === undefined || (Array.isArray(value) && value.every(isRecipeStep));

function isRecipeRole(value: unknown): value is RecipeRole {
  return isObject(value) && isText(value['channel']) && isSteps(value['chain']);
}

const isOptional = (value: unknown, is: (value: unknown) => boolean): boolean => value === undefined || is(value);

function isRecipeFusion(value: unknown): value is RecipeFusion {
  return isObject(value) && isOptional(value['gradient'], isText) && isOptional(value['colours'], isText) && isOptional(value['strength'], isCount);
}

function isDifferenceTerm(value: unknown): value is DifferenceTerm {
  return (
    isObject(value) &&
    isRole(value['plus']) &&
    (value['minus'] === undefined || value['minus'] === null || isRole(value['minus'])) &&
    isInteger(value['from']) &&
    isInteger(value['to'])
  );
}

function isDifferenceMerge(value: unknown): value is DifferenceMerge {
  if (!isObject(value) || value['kind'] !== 'difference') return false;
  const terms = value['terms'];
  return isObject(terms) && ROLES.every((role) => isDifferenceTerm(terms[role]));
}

function isLookupMerge(value: unknown): value is LookupMerge {
  return (
    isObject(value) &&
    (value['kind'] === 'lookup2d' || value['kind'] === 'geocolor') &&
    isText(value['table']) &&
    (value['curve'] === undefined || value['curve'] === null || isText(value['curve'])) &&
    (value['columnCurve'] === undefined || value['columnCurve'] === null || isText(value['columnCurve'])) &&
    isOptional(value['strength'], isCount) &&
    (value['fusion'] === undefined || value['fusion'] === null || isRecipeFusion(value['fusion']))
  );
}

function isRecipeMerge(value: unknown): value is RecipeMerge {
  return isLookupMerge(value) || isDifferenceMerge(value);
}

export function isRecipe(value: unknown): value is Recipe {
  return (
    isObject(value) &&
    value['schema'] === 1 &&
    isText(value['name']) &&
    (value['description'] === undefined || isText(value['description'])) &&
    isObject(value['roles']) &&
    ROLES.every((role) => isRecipeRole((value['roles'] as Json)[role])) &&
    (value['merge'] === undefined || isRecipeMerge(value['merge'])) &&
    isSteps(value['finish'])
  );
}

function isExample(value: unknown): value is ExampleRecipe {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['title']) &&
    isText(value['note']) &&
    value['example'] === true &&
    Array.isArray(value['requires']) &&
    value['requires'].every(isText) &&
    (value['credit'] === undefined || value['credit'] === null || isText(value['credit'])) &&
    isRecipe(value['recipe'])
  );
}

export function isSavedRecipe(value: unknown): value is SavedRecipe {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    isTextOrNull(value['description']) &&
    value['example'] === false &&
    isText(value['createdAt']) &&
    isText(value['updatedAt']) &&
    isRecipe(value['recipe'])
  );
}

function isLimits(value: unknown): value is CompositionLimits {
  return (
    isObject(value) &&
    [
      'maxRecipes',
      'maxRecipeBytes',
      'maxIdChars',
      'maxNameChars',
      'maxDescriptionChars',
      'maxChannelChars',
      'maxSteps',
      'minPreviewSide',
      'maxPreviewSide',
      'maxVersions',
    ].every((name) => isCount(value[name]))
  );
}

export function isCompositionCatalog(value: unknown): value is CompositionCatalog {
  return (
    isObject(value) &&
    Array.isArray(value['roles']) &&
    value['roles'].every(isRole) &&
    isCount(value['schema']) &&
    isCount(value['toleranceSeconds']) &&
    Array.isArray(value['examples']) &&
    value['examples'].every(isExample) &&
    Array.isArray(value['recipes']) &&
    value['recipes'].every(isSavedRecipe) &&
    isLimits(value['limits'])
  );
}

function isScanProduct(value: unknown): value is ScanProduct {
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
    isCountOrNull(value['bitDepth']) &&
    isCount(value['sizeBytes'])
  );
}

function isReason(value: unknown): value is Reason {
  return isObject(value) && isText(value['code']) && isText(value['message']);
}

function isSibling(value: unknown): value is ScanSibling {
  return (
    isScanProduct(value) &&
    isInteger((value as unknown as Json)['offsetMs']) &&
    typeof (value as unknown as Json)['usable'] === 'boolean' &&
    ((value as unknown as Json)['reason'] === null || isReason((value as unknown as Json)['reason'])) &&
    typeof (value as unknown as Json)['anchor'] === 'boolean'
  );
}

export function isScanSiblings(value: unknown): value is ScanSiblings {
  return (
    isObject(value) &&
    isScanProduct(value['anchor']) &&
    isCount(value['toleranceSeconds']) &&
    Array.isArray(value['items']) &&
    value['items'].every(isSibling)
  );
}

function isResolvedRole(value: unknown): value is ResolvedRole {
  if (!isObject(value) || !isRole(value['role']) || !isText(value['channel'])) return false;
  const { status, product, reason } = value;
  if (status === 'found') {
    return isScanProduct(product) && isInteger((product as unknown as Json)['offsetMs']) && reason === undefined;
  }
  if (status === 'missing' || status === 'refused') return product === undefined && isReason(reason);
  return false;
}

export function isResolution(value: unknown): value is Resolution {
  return (
    isObject(value) &&
    isScanProduct(value['anchor']) &&
    isCount(value['toleranceSeconds']) &&
    isRecipe(value['recipe']) &&
    Array.isArray(value['roles']) &&
    value['roles'].every(isResolvedRole) &&
    typeof value['complete'] === 'boolean'
  );
}

export function isSavedComposition(value: unknown): value is SavedComposition {
  return (
    isObject(value) &&
    value['kind'] === 'composition' &&
    isSavedEnhancement(value) &&
    value.version.derivation === 'composition' &&
    isCount(value['gridWidthPx']) &&
    isCount(value['gridHeightPx'])
  );
}

export function isPutRecipeResult(value: unknown): value is PutRecipeResult {
  return isObject(value) && typeof value['created'] === 'boolean' && isSavedRecipe(value['recipe']);
}

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;
type Requester = Pick<ApiClient, 'request'>;

/** `GET /api/v1/image-compositions`: the roles, the tolerance, the examples, the saved recipes and the limits. */
export function fetchCompositions(client: Requester, options?: Options): Promise<CompositionCatalog> {
  return client.request('/api/v1/image-compositions', isCompositionCatalog, options);
}

/** `GET /api/v1/products/{id}/scan-siblings`. */
export function fetchScanSiblings(client: Requester, id: string, options?: Options): Promise<ScanSiblings> {
  return client.request(`/api/v1/products/${encodeURIComponent(id)}/scan-siblings`, isScanSiblings, options);
}

/** What a resolution starts from: a recipe, or the identifier of a saved recipe or of an example. */
export type ResolveSubject = { readonly recipe: Recipe } | { readonly recipeId: string };

/**
 * `POST /api/v1/compositions/resolve`: for each role the original of the scan of `anchor` to use, or why there is none.
 * Nothing is read from the images and nothing is stored.
 */
export function resolveComposition(client: Requester, subject: ResolveSubject, anchor: string, options?: Options): Promise<Resolution> {
  return client.request('/api/v1/compositions/resolve', isResolution, { ...options, method: 'POST', body: { ...subject, anchor } });
}

/**
 * `POST /api/v1/compositions/preview`: the picture of the composition, an 8-bit RGB PNG of at most `maxSide` pixels. Never
 * throws for a failed request (see `previewEnhancement`): `image.invalid_recipe` and `image.composition_mismatch` come back
 * in the result with the fields that name the member or the role at fault.
 */
export function previewComposition(
  recipe: Recipe,
  sources: Sources,
  maxSide: number,
  signal: AbortSignal,
  fetcher?: typeof fetch,
  post: readonly ChainStep[] = [],
): Promise<PreviewResult> {
  // The steps after the combination (task 273) are sent only when there are some.
  return postPicture('/api/v1/compositions/preview', { recipe, sources, maxSide, ...(post.length === 0 ? {} : { post }) }, signal, fetcher);
}

/**
 * `POST /api/v1/compositions`: composes the full-size originals and stores the result as a derived version with its three
 * parents. `201` created, `200` already stored. `image.invalid_recipe` (400), `image.composition_mismatch` (409),
 * `image.too_many_versions` (429).
 */
export function saveComposition(
  client: Requester,
  recipe: Recipe,
  sources: Sources,
  options?: Options,
  post: readonly ChainStep[] = [],
): Promise<SavedComposition> {
  return client.request('/api/v1/compositions', isSavedComposition, {
    ...options,
    method: 'POST',
    body: { recipe, sources, ...(post.length === 0 ? {} : { post }) },
    // Three full originals are decoded and the result written: far longer than the default limit.
    timeoutMs: options?.timeoutMs ?? 180_000,
  });
}

/**
 * `PUT /api/v1/composition-recipes/{id}`: `201` new, `200` replaced. `image.recipe_exists` (409) when the identifier is taken
 * and `replace` is not set; `image.invalid_recipe` (400); `image.recipe_library_full` (429).
 */
export function putRecipe(client: Requester, id: string, recipe: Recipe, replace: boolean, options?: Options): Promise<PutRecipeResult> {
  return client.request(`/api/v1/composition-recipes/${encodeURIComponent(id)}`, isPutRecipeResult, {
    ...options,
    method: 'PUT',
    body: replace ? { recipe, replace: true } : { recipe },
  });
}

const isNothing = (value: unknown): value is null => value === null;

/** `DELETE /api/v1/composition-recipes/{id}`: `204`; `image.recipe_not_found` (404) when it is already gone. */
export function deleteRecipe(client: Requester, id: string, options?: Options): Promise<null> {
  return client.request(`/api/v1/composition-recipes/${encodeURIComponent(id)}`, isNothing, { ...options, method: 'DELETE' });
}

/** What the screen needs from the API to compose. */
export interface CompositionServices {
  readonly getCompositions: (options?: { readonly signal?: AbortSignal }) => Promise<CompositionCatalog>;
  readonly getScanSiblings: (id: string, options?: { readonly signal?: AbortSignal }) => Promise<ScanSiblings>;
  readonly resolve: (subject: ResolveSubject, anchor: string, options?: { readonly signal?: AbortSignal }) => Promise<Resolution>;
  /** `post`: the map overlay and the legend band applied after the combination (task 273). */
  readonly saveComposition: (recipe: Recipe, sources: Sources, post?: readonly ChainStep[]) => Promise<SavedComposition>;
  readonly putRecipe: (id: string, recipe: Recipe, replace: boolean) => Promise<PutRecipeResult>;
  readonly deleteRecipe: (id: string) => Promise<null>;
}

/** The steps of a recipe as chain steps (every parameter named; a step written without them has none). */
export function chainOf(steps: readonly RecipeStep[] | undefined): readonly ChainStep[] {
  return (steps ?? []).map((step) => ({
    id: step.id,
    ...(step.version === undefined ? {} : { version: step.version }),
    parameters: step.parameters ?? {},
  }));
}
