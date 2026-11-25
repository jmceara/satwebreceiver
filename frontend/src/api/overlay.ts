// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The map layers of an image (task 246): country borders (with coastlines and lakes), state and province lines and a
 * latitude/longitude graticule, projected by the server into the native projection of a GOES-R image. The viewer draws them
 * as vectors over the picture; nothing here touches the image. The shapes are those of `crates/swr-api/src/overlay.rs`.
 */
import type { ApiClient, RequestOptions } from './client';
import { isApiClientError } from './errors';
import type { DerivedSource } from './types';

/** The layers the server draws, in the order it answers them. */
export const MAP_LAYERS = ['borders', 'states', 'grid'] as const;
export type MapLayerId = (typeof MAP_LAYERS)[number];

/** The graticule spacings the interface offers, in degrees; the server accepts every whole number from 1 to 30. */
export const GRID_STEPS = [5, 10, 15, 30] as const;
export const DEFAULT_GRID_STEP = 10;
export const MIN_GRID_STEP = 1;
export const MAX_GRID_STEP = 30;

/** One layer: a list of lines, each the flat list `[x0, y0, x1, y1, ...]` of pixels of the image (a pixel centre is a whole number). */
export interface MapLayer {
  readonly id: MapLayerId;
  readonly lines: readonly (readonly number[])[];
}

/** The answer for an image with a native navigation. */
export interface GeoreferencedOverlay {
  readonly id: string;
  readonly georeferenced: true;
  /** The size of the image the coordinates refer to: scale by rendition size over this for a reduced picture. */
  readonly widthPx: number;
  readonly heightPx: number;
  readonly gridStepDegrees: number;
  /** Who made the map data, as the server gives it. */
  readonly credit: string;
  /** The layers asked for, in the order of `MAP_LAYERS`. */
  readonly layers: readonly MapLayer[];
  /** A derived image (task 292): the source whose navigation it inherits. */
  readonly navigationFrom?: DerivedSource;
}

/** The answer for an image that cannot be projected (no navigation, or a derived version that inherits none): nothing is drawn. */
export interface UnreferencedOverlay {
  readonly id: string;
  readonly georeferenced: false;
  /** A stable English sentence; the interface translates the ones it knows. */
  readonly reason: string;
  readonly credit: string;
  readonly layers: readonly [];
}

export type MapOverlay = GeoreferencedOverlay | UnreferencedOverlay;

type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isText(value: unknown): value is string {
  return typeof value === 'string';
}

function isDimension(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value > 0;
}

/** One line: at least two points, an even count of finite numbers. */
function isLine(value: unknown): value is readonly number[] {
  return (
    Array.isArray(value) &&
    value.length >= 4 &&
    value.length % 2 === 0 &&
    value.every((coordinate) => typeof coordinate === 'number' && Number.isFinite(coordinate))
  );
}

function isLayer(value: unknown): value is MapLayer {
  return isObject(value) && (MAP_LAYERS as readonly unknown[]).includes(value['id']) && Array.isArray(value['lines']) && value['lines'].every(isLine);
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/overlay`. */
export function isMapOverlay(value: unknown): value is MapOverlay {
  if (!isObject(value) || !isText(value['id']) || !isText(value['credit']) || !Array.isArray(value['layers'])) return false;
  if (value['georeferenced'] === false) {
    return isText(value['reason']) && value['layers'].length === 0 && value['widthPx'] === undefined;
  }
  if (value['georeferenced'] !== true) return false;
  const step = value['gridStepDegrees'];
  const ids = value['layers'].map((layer: unknown) => (isObject(layer) ? layer['id'] : null));
  const from = value['navigationFrom'];
  return (
    (from === undefined || (isObject(from) && isText(from['id']) && isText(from['role']) && (from['channel'] === null || isText(from['channel'])))) &&
    isDimension(value['widthPx']) &&
    isDimension(value['heightPx']) &&
    typeof step === 'number' &&
    Number.isInteger(step) &&
    step >= MIN_GRID_STEP &&
    step <= MAX_GRID_STEP &&
    value['layers'].every(isLayer) &&
    // A layer is answered once.
    new Set(ids).size === ids.length
  );
}

/** The layers in the order the server answers them, each once, whatever order or repetition `layers` came in. */
export function canonicalLayers(layers: readonly MapLayerId[]): readonly MapLayerId[] {
  return MAP_LAYERS.filter((id) => layers.includes(id));
}

/** The address of the layers of a product: the comma list is written as it is, the identifier is encoded. */
export function overlayPath(productId: string, layers: readonly MapLayerId[], gridStep: number): string {
  const list = canonicalLayers(layers).join(',');
  return `/api/v1/products/${encodeURIComponent(productId)}/overlay?layers=${list}&gridStep=${String(Math.trunc(gridStep))}`;
}

type Requester = Pick<ApiClient, 'request'>;
type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;

/**
 * `GET /api/v1/products/{id}/overlay`: the map lines of an image in its own pixels. An image the server cannot project
 * (no navigation, a derived version) is a successful answer with `georeferenced: false` and the reason.
 * `image.not_an_image` (404) and the 400 codes `image.invalid_layers`, `image.invalid_grid_step` and
 * `image.unknown_parameter` are thrown as `ApiClientError`.
 */
export function getOverlay(
  client: Requester,
  productId: string,
  layers: readonly MapLayerId[],
  gridStep: number = DEFAULT_GRID_STEP,
  options?: Options,
): Promise<MapOverlay> {
  return client.request(overlayPath(productId, layers, gridStep), isMapOverlay, options);
}

/** What the viewer needs of the application to ask for the lines. */
export type OverlayApi = (productId: string, layers: readonly MapLayerId[], gridStep: number, options?: Options) => Promise<MapOverlay>;

/** What a failed request means for the person: the product is not an image, the request was refused, or it simply failed. */
export type OverlayFailure = 'notAnImage' | 'refused' | 'failed';

export function overlayFailure(error: unknown): OverlayFailure {
  if (!isApiClientError(error)) return 'failed';
  if (error.code === 'image.not_an_image') return 'notAnImage';
  if (['image.invalid_layers', 'image.invalid_grid_step', 'image.unknown_parameter'].includes(error.code)) return 'refused';
  return 'failed';
}
