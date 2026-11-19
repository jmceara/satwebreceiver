// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The enhancement resources (task 096): the operations the server knows with the descriptors of their
 * parameters, the preview of an operation chain (a PNG, not JSON), the derived versions a chain stores
 * and the picture of one of them. A derived version is always a new file: the original is never
 * modified. The shapes are those of `crates/swr-api/src/enhance.rs`.
 */
import type { ApiClient, RequestOptions } from './client';
import { ApiClientError, CLIENT_ERROR_CODES } from './errors';
import { isApiErrorBody } from './guards';

/** A parameter of an operation, as the server describes it; the interface builds its form from this. */
export type ParameterDescriptor =
  | {
      readonly name: string;
      readonly type: 'integer';
      readonly min: number;
      readonly max: number;
      readonly default: number;
      /** The value is shown divided by this (a `scale` of 100 shows hundredths). */
      readonly scale: number;
      readonly unit: string;
    }
  | { readonly name: string; readonly type: 'boolean'; readonly default: boolean; readonly unit: string }
  | {
      readonly name: string;
      readonly type: 'choice';
      readonly options: readonly string[];
      readonly default: string;
      readonly unit: string;
    }
  | {
      readonly name: string;
      readonly type: 'text';
      /** Most characters (ASCII; tabs and line feeds allowed) the server reads. An empty text is the default. */
      readonly maxLength: number;
      readonly unit: string;
    };

/**
 * What an operation takes in and gives out: `gray` is a grayscale image in and out; `grayToColor` makes an 8-bit
 * colour image, so only an `any` step can follow it; `any` takes a grayscale or a colour image and gives the same kind
 * (the annotation band of task 248).
 */
export type OperationChannels = 'gray' | 'grayToColor' | 'any';

export interface OperationInfo {
  readonly id: string;
  readonly version: number;
  readonly bitDepth: string;
  readonly channels: OperationChannels;
  readonly parameters: readonly ParameterDescriptor[];
}

/** `GET /api/v1/image-operations`. */
export interface OperationList {
  readonly operations: readonly OperationInfo[];
  /** Most steps a chain can have. */
  readonly maxSteps: number;
  readonly minPreviewSide: number;
  readonly maxPreviewSide: number;
}

export type ParameterValue = number | boolean | string;

/** One step of a chain as the API reads and writes it. */
export interface ChainStep {
  readonly id: string;
  readonly version?: number;
  readonly parameters: Readonly<Record<string, ParameterValue>>;
}

/** A derived version made by enhancement. */
export interface EnhancementVersion {
  readonly id: string;
  readonly kind: string;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  readonly bitDepth: number | null;
  /** Channels of the image: 1 grayscale, 3 RGB, 4 RGBA (a version stored before colour versions existed reports 1). */
  readonly channels: 1 | 3 | 4;
  readonly sizeBytes: number;
  readonly createdAt: string;
  readonly fileName: string;
  readonly checksum: string;
  readonly checksumAlgorithm: string;
  /** The chain that made it, with every parameter; `null` when its metadata is missing. */
  readonly chain: readonly ChainStep[] | null;
  readonly digest: string | null;
  readonly available: boolean;
  /**
   * How it was made: `chain` (an operation chain on one original), `composition` (an RGB composition of three originals,
   * task 104) or `composite` (two renditions combined by a blend, a layer or a day/night merge, task 247); the last two have
   * `parents` and `recipe` instead of a chain. Absent in an answer of a server older than task 104, which means a chain.
   */
  readonly derivation?: 'chain' | 'composition' | 'composite' | undefined;
  /** A composition: its parents by role, red first. A composite: its parents by slot, base first. */
  readonly parents?: readonly VersionParent[] | undefined;
  /** A composition or a composite: the recipe it was made with, as the server holds it (left out when its metadata is damaged). */
  readonly recipe?: Readonly<Record<string, unknown>> | undefined;
  /** A composition or a composite: the short digest of the canonical recipe. */
  readonly recipeDigest?: string | undefined;
}

/**
 * One parent of a composition or of a composite: the original that fed a role (an RGB composition) or a slot (a composite:
 * `base.red`, `base.green`, `base.blue`, `base` or `top`). A parent has the one or the other.
 */
export interface VersionParent {
  readonly role?: 'red' | 'green' | 'blue' | undefined;
  /** The slot of a composite parent (task 247). */
  readonly slot?: string | undefined;
  readonly id: string;
  readonly checksum?: string | undefined;
  /** The channel the recipe asked for the role. */
  readonly channel?: string | undefined;
  /** The parent is still in the index. */
  readonly available: boolean;
}

/** Whether a stored version is an RGB composition of several originals. */
export function isComposition(version: Pick<EnhancementVersion, 'derivation'>): boolean {
  return version.derivation === 'composition';
}

/** Whether a stored version is a composite of two renditions of a scan (task 247): a blend, a layer or a day/night merge. */
export function isComposite(version: Pick<EnhancementVersion, 'derivation'>): boolean {
  return version.derivation === 'composite';
}

/**
 * Whether a stored version is a colour image. A colour version is a result to look at: no chain can start from it
 * (the server answers `422 image.enhancement_unavailable`), so the interface does not offer to enhance it.
 */
export function isColourVersion(version: Pick<EnhancementVersion, 'channels'>): boolean {
  return version.channels > 1;
}

/** `GET /api/v1/products/{id}/enhancements`. */
export interface EnhancementList {
  readonly items: readonly EnhancementVersion[];
  readonly maxVersions: number;
}

/** `POST /api/v1/products/{id}/enhancements`: `201` created, `200` the same chain was stored before. */
export interface SavedEnhancement {
  readonly created: boolean;
  readonly version: EnhancementVersion;
}

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const isText = (value: unknown): value is string => typeof value === 'string';
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && value >= 0;
const isCountOrNull = (value: unknown): value is number | null => value === null || isCount(value);

function isParameter(value: unknown): value is ParameterDescriptor {
  if (!isObject(value) || !isText(value['name']) || !isText(value['unit'])) return false;
  switch (value['type']) {
    case 'integer':
      return (
        [value['min'], value['max'], value['default']].every((n) => typeof n === 'number' && Number.isInteger(n)) &&
        typeof value['scale'] === 'number' &&
        Number.isInteger(value['scale']) &&
        value['scale'] >= 1
      );
    case 'boolean':
      return typeof value['default'] === 'boolean';
    case 'choice':
      return Array.isArray(value['options']) && value['options'].every(isText) && isText(value['default']);
    case 'text':
      return isCount(value['maxLength']) && value['maxLength'] >= 1;
    default:
      return false;
  }
}

function isOperation(value: unknown): value is OperationInfo {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isCount(value['version']) &&
    isText(value['bitDepth']) &&
    (value['channels'] === 'gray' || value['channels'] === 'grayToColor' || value['channels'] === 'any') &&
    Array.isArray(value['parameters']) &&
    value['parameters'].every(isParameter)
  );
}

export function isOperationList(value: unknown): value is OperationList {
  return (
    isObject(value) &&
    Array.isArray(value['operations']) &&
    value['operations'].every(isOperation) &&
    isCount(value['maxSteps']) &&
    isCount(value['minPreviewSide']) &&
    isCount(value['maxPreviewSide'])
  );
}

function isStep(value: unknown): value is ChainStep {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isObject(value['parameters']) &&
    Object.values(value['parameters']).every((v) => ['number', 'boolean', 'string'].includes(typeof v))
  );
}

const isRoleName = (value: unknown): boolean => value === 'red' || value === 'green' || value === 'blue';

function isParent(value: unknown): value is VersionParent {
  return (
    isObject(value) &&
    (value['role'] === undefined || isRoleName(value['role'])) &&
    (value['slot'] === undefined || (isText(value['slot']) && value['slot'] !== '')) &&
    (value['role'] !== undefined || value['slot'] !== undefined) &&
    isText(value['id']) &&
    (value['checksum'] === undefined || isText(value['checksum'])) &&
    (value['channel'] === undefined || isText(value['channel'])) &&
    typeof value['available'] === 'boolean'
  );
}

/** The members a composition adds to a version; a chain version has none, and a damaged composition has no recipe. */
function isDerivation(value: Json): boolean {
  const { derivation } = value;
  if (derivation !== undefined && derivation !== 'chain' && derivation !== 'composition' && derivation !== 'composite') return false;
  if (derivation === 'composition' || derivation === 'composite') {
    // A composition names its parents by role, a composite by slot.
    const named = derivation === 'composite' ? 'slot' : 'role';
    const parents: unknown = value['parents'];
    if (!(Array.isArray(parents) && parents.every((parent) => isParent(parent) && (parent as unknown as Json)[named] !== undefined))) return false;
  }
  return (
    (value['parents'] === undefined || (Array.isArray(value['parents']) && value['parents'].every(isParent))) &&
    (value['recipe'] === undefined || isObject(value['recipe'])) &&
    (value['recipeDigest'] === undefined || isText(value['recipeDigest']))
  );
}

function isVersion(value: unknown): value is EnhancementVersion {
  return (
    isObject(value) &&
    isDerivation(value) &&
    isText(value['id']) &&
    isText(value['kind']) &&
    isCountOrNull(value['widthPx']) &&
    isCountOrNull(value['heightPx']) &&
    isCountOrNull(value['bitDepth']) &&
    (value['channels'] === 1 || value['channels'] === 3 || value['channels'] === 4) &&
    isCount(value['sizeBytes']) &&
    isText(value['createdAt']) &&
    isText(value['fileName']) &&
    isText(value['checksum']) &&
    isText(value['checksumAlgorithm']) &&
    (value['chain'] === null || (Array.isArray(value['chain']) && value['chain'].every(isStep))) &&
    (value['digest'] === null || isText(value['digest'])) &&
    typeof value['available'] === 'boolean'
  );
}

export function isEnhancementList(value: unknown): value is EnhancementList {
  return isObject(value) && Array.isArray(value['items']) && value['items'].every(isVersion) && isCount(value['maxVersions']);
}

export function isSavedEnhancement(value: unknown): value is SavedEnhancement {
  return isObject(value) && typeof value['created'] === 'boolean' && isVersion(value['version']);
}

function productPath(id: string): string {
  return `/api/v1/products/${encodeURIComponent(id)}`;
}

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;

/** `GET /api/v1/image-operations`. */
export function getImageOperations(client: Pick<ApiClient, 'request'>, options?: Options): Promise<OperationList> {
  return client.request('/api/v1/image-operations', isOperationList, options);
}

/** `GET /api/v1/products/{id}/enhancements`. */
export function getEnhancements(client: Pick<ApiClient, 'request'>, id: string, options?: Options): Promise<EnhancementList> {
  return client.request(`${productPath(id)}/enhancements`, isEnhancementList, options);
}

/**
 * `POST /api/v1/products/{id}/enhancements`: runs the chain on the full original and stores the result as a derived
 * version. `image.invalid_chain` (400) names the step and parameter in its `fields`.
 */
export function saveEnhancement(
  client: Pick<ApiClient, 'request'>,
  id: string,
  chain: readonly ChainStep[],
  options?: Options,
): Promise<SavedEnhancement> {
  return client.request(`${productPath(id)}/enhancements`, isSavedEnhancement, {
    ...options,
    method: 'POST',
    body: { chain },
    // The full original is decoded and the result written: far longer than the default limit.
    timeoutMs: options?.timeoutMs ?? 120_000,
  });
}

/** Address of the picture of a stored version; `maxSide` is 1024, 2048 or 4096 (omitted: the full size). */
export function enhancementPictureUrl(id: string, version: string, maxSide?: number): string {
  const query = maxSide === undefined ? '' : `?maxSide=${String(maxSide)}`;
  return `${productPath(id)}/enhancements/${encodeURIComponent(version)}/image${query}`;
}

/** What the server says about a preview, from the headers of its answer. */
export interface PreviewMeta {
  readonly width: number;
  readonly height: number;
  readonly sourceWidth: number;
  readonly sourceHeight: number;
  /** Significant bits of the image the picture shows; the stored version keeps them. */
  readonly bitDepth: number;
  /** The picture is reduced to the asked size. */
  readonly reduced: boolean;
  /** Channels of the picture: 1 gray, 3 colour, 4 colour with transparency. */
  readonly channels: number;
  /** The product the picture was made from, when the server names it (the preview of a rule, task 249). */
  readonly productId?: string | undefined;
}

/** Whether any step of `chain` makes a colour image (nothing can follow it; the result is stored as a colour version). */
export function makesColour(operations: readonly OperationInfo[], chain: readonly { readonly id: string }[]): boolean {
  return chain.some((step) => operations.find((operation) => operation.id === step.id)?.channels === 'grayToColor');
}

export type PreviewResult =
  | { readonly ok: true; readonly blob: Blob; readonly meta: PreviewMeta }
  | { readonly ok: false; readonly error: ApiClientError; readonly retryAfterSeconds: number | null };

function numberHeader(response: Response, name: string): number {
  const value = Number(response.headers.get(name));
  return Number.isFinite(value) ? value : 0;
}

/**
 * `POST /api/v1/products/{id}/enhancements/preview`: the picture of the chain on the original reduced to `maxSide`: an
 * 8-bit PNG (gray, RGB or RGBA). Never throws for a failed request: the failure comes back in the result, with the `Retry-After` of
 * a `429 image.enhancement_busy`. A request cancelled through `signal` rejects with its abort error.
 */
export function previewEnhancement(
  id: string,
  chain: readonly ChainStep[],
  maxSide: number,
  signal: AbortSignal,
  fetcher?: typeof fetch,
): Promise<PreviewResult> {
  return postPicture(`${productPath(id)}/enhancements/preview`, { chain, maxSide }, signal, fetcher);
}

/** The histogram of an image or of the result of a chain (task 099), as `POST .../enhancements/histogram` answers it. */
export interface Histogram {
  /** Significant bits of the image the histogram is of (the transmitted depth). */
  readonly bitDepth: number;
  /** The largest count of that depth. */
  readonly maxValue: number;
  /** Samples per bin, from the lowest counts to the highest. */
  readonly bins: readonly number[];
  /** Samples counted. */
  readonly total: number;
  /** Samples left out because they stand for lines that were never received. */
  readonly excluded: number;
}

export function isHistogram(value: unknown): value is Histogram {
  if (typeof value !== 'object' || value === null) return false;
  const found = value as Record<string, unknown>;
  return (
    typeof found.bitDepth === 'number' &&
    typeof found.maxValue === 'number' &&
    typeof found.total === 'number' &&
    typeof found.excluded === 'number' &&
    Array.isArray(found.bins) &&
    found.bins.every((bin) => typeof bin === 'number')
  );
}

/**
 * `POST /api/v1/products/{id}/enhancements/histogram`: the histogram of the chain on the original reduced to `maxSide`
 * (an empty chain: of the image itself), grouped into `bins`. The fill of the lines never received is not counted.
 * Rejects with the failure, as the other requests of the client do.
 */
export function getHistogram(
  client: Pick<ApiClient, 'request'>,
  id: string,
  chain: readonly ChainStep[],
  maxSide: number,
  bins: number,
  options?: Options,
): Promise<Histogram> {
  return client.request(`${productPath(id)}/enhancements/histogram`, isHistogram, {
    ...options,
    method: 'POST',
    body: { chain, maxSide, bins },
  });
}

/**
 * Posts `payload` as JSON to a resource that answers a PNG (the preview of a chain, the preview of a composition) and reads
 * the picture and its headers. Never throws for a failed request; see {@link previewEnhancement}.
 */
export async function postPicture(
  path: string,
  payload: unknown,
  signal: AbortSignal,
  fetcher: typeof fetch = (input, init) => window.fetch(input, init),
): Promise<PreviewResult> {
  let response: Response;
  try {
    response = await fetcher(path, {
      method: 'POST',
      headers: { 'Content-Type': 'application/json', Accept: 'image/png, application/json' },
      body: JSON.stringify(payload),
      cache: 'no-store',
      credentials: 'same-origin',
      signal,
    });
  } catch (cause) {
    if (signal.aborted) throw cause;
    return {
      ok: false,
      retryAfterSeconds: null,
      error: new ApiClientError({
        kind: 'network',
        code: CLIENT_ERROR_CODES.network,
        message: 'The application could not be reached.',
        status: null,
        cause,
      }),
    };
  }
  if (response.ok) {
    const blob = await response.blob();
    return {
      ok: true,
      blob,
      meta: {
        width: numberHeader(response, 'X-Image-Width'),
        height: numberHeader(response, 'X-Image-Height'),
        sourceWidth: numberHeader(response, 'X-Source-Width'),
        sourceHeight: numberHeader(response, 'X-Source-Height'),
        bitDepth: numberHeader(response, 'X-Image-Bit-Depth'),
        reduced: response.headers.get('X-Image-Reduced') === 'true',
        // A server that does not say makes a gray picture.
        channels: numberHeader(response, 'X-Image-Channels') || 1,
        productId: response.headers.get('X-Product-Id') ?? undefined,
      },
    };
  }
  let body: unknown = null;
  try {
    body = await response.json();
  } catch {
    // Not an error body of the API: the status says what happened.
  }
  const retry = Number(response.headers.get('Retry-After'));
  const retryAfterSeconds = Number.isFinite(retry) && retry > 0 ? retry : null;
  if (isApiErrorBody(body)) {
    const { error } = body;
    return {
      ok: false,
      retryAfterSeconds,
      error: new ApiClientError({
        kind: 'api',
        code: error.code,
        message: error.message,
        status: response.status,
        errorClass: error.class,
        requestId: error.requestId,
        fields: error.fields ?? [],
      }),
    };
  }
  return {
    ok: false,
    retryAfterSeconds,
    error: new ApiClientError({
      kind: 'malformed',
      code: CLIENT_ERROR_CODES.unexpected,
      message: 'The server answered with an unexpected error.',
      status: response.status,
    }),
  };
}

/** One colour of the bar of a legend (task 248): where it is (0 to 1), as `#rrggbb`, with its opacity (0 to 255). */
export interface LegendStop {
  readonly position: number;
  readonly color: string;
  readonly alpha: number;
}

/** One tick of the legend: the value in the unit, in degrees Celsius for kelvin, and where it is on the bar (0 to 1). */
export interface LegendTick {
  readonly text: string;
  readonly celsius: string | null;
  readonly position: number;
  /** The colour changes abruptly here (the 238 K step of the Goestools gradient). */
  readonly hardStep: boolean;
}

/** What the colours of a picture mean, generated by the server from the gradient or the colour map that made them. */
export interface LegendBar {
  /** The unit of the values; empty when the colours stand for counts. */
  readonly unit: string;
  readonly kelvin: boolean;
  readonly stops: readonly LegendStop[];
  readonly ticks: readonly LegendTick[];
}

/** The caption fields a product has (`satellite`, `product`, `channel`, `region`, `time`, `recipe`, `station`). */
export type CaptionFacts = Readonly<Record<string, string>>;

/** `POST .../enhancements/legend`: the legend and the caption facts of a chain. */
export interface LegendAnswer {
  /** `null` for a picture with no scale: grayscale, or a false-colour table in two dimensions (a caption only). */
  readonly legend: LegendBar | null;
  readonly facts: CaptionFacts;
  readonly colour: boolean;
}

function isLegendStop(value: unknown): value is LegendStop {
  return isObject(value) && typeof value['position'] === 'number' && isText(value['color']) && typeof value['alpha'] === 'number';
}

function isLegendTick(value: unknown): value is LegendTick {
  return (
    isObject(value) &&
    isText(value['text']) &&
    (value['celsius'] === null || isText(value['celsius'])) &&
    typeof value['position'] === 'number' &&
    typeof value['hardStep'] === 'boolean'
  );
}

export function isLegendAnswer(value: unknown): value is LegendAnswer {
  if (!isObject(value) || typeof value['colour'] !== 'boolean' || !isObject(value['facts'])) return false;
  if (!Object.values(value['facts']).every((fact) => typeof fact === 'string')) return false;
  const legend = value['legend'];
  if (legend === null) return true;
  return (
    isObject(legend) &&
    typeof legend['unit'] === 'string' &&
    typeof legend['kelvin'] === 'boolean' &&
    Array.isArray(legend['stops']) &&
    legend['stops'].every(isLegendStop) &&
    Array.isArray(legend['ticks']) &&
    legend['ticks'].every(isLegendTick)
  );
}

/**
 * `POST /api/v1/products/{id}/enhancements/legend`: what the colours of the picture of `chain` mean (a colour bar and ticks in the
 * unit of the values, in degrees Celsius too for kelvin) and the values a caption can use. Any `annotate` step of the chain is
 * ignored (it only adds the band). Rejects with the failure, as the other requests of the client do.
 */
export function getLegend(
  client: Pick<ApiClient, 'request'>,
  id: string,
  chain: readonly ChainStep[],
  maxTicks: number,
  options?: Options,
): Promise<LegendAnswer> {
  return client.request(`${productPath(id)}/enhancements/legend`, isLegendAnswer, {
    ...options,
    method: 'POST',
    body: { chain, maxTicks },
  });
}

/** Whether `chain` already ends with the annotation band (task 248): the legend and the caption are in the picture. */
export function hasBand(chain: readonly { readonly id: string }[]): boolean {
  return chain.some((step) => step.id === 'annotate');
}

/** The step that appends the legend and the caption below the image, in the language of the interface. */
export function annotateStep(language: string): ChainStep {
  return { id: 'annotate', parameters: { position: 'bottom', legend: true, caption: true, language: language === 'pt-BR' ? 'pt-BR' : 'en' } };
}
