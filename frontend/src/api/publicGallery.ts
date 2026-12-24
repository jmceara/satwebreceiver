// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The public gallery (task 274, ADR-036): the shapes, guards and addresses of the read-only routes
 * under `/api/v1/public/gallery`, answered without a session. While the gallery is off every route
 * answers `404 public.not_found`; a product that is not published answers the same.
 */
import { canonicalLayers, type MapLayerId } from './overlay';
import { isInheritedSources, isProductCalibration } from './guards';
import type { InheritedSources, ProductCalibration } from './types';

/** Base of every public gallery route. */
export const PUBLIC_GALLERY_PATH = '/api/v1/public/gallery';
/** The code of every refusal of the public gallery: off, or not a published product. */
export const PUBLIC_NOT_FOUND_CODE = 'public.not_found';
/** The client route of the public page. */
export const PUBLIC_PAGE_PATH = '/public';

/** The kinds of product a selector names. */
export type PublicSelectorKind = 'rule' | 'channel' | 'title' | 'animation';

/** One published product, as the configuration writes it (`rule:…`, `channel:…`, `title:…`, `animation:…`). */
export interface PublicSelector {
  readonly selector: string;
  readonly kind: PublicSelectorKind;
  readonly value: string;
  /** The name of a rule of automatic enhanced products; absent for the others. */
  readonly name?: string | undefined;
}

/** One field of the public search and the operators it takes (task 393). */
export interface PublicSearchField {
  readonly field: string;
  readonly operators: readonly string[];
  /** The values of an enumeration (`kind`); absent for free text. */
  readonly values?: readonly string[] | undefined;
}

/** The bounds the server enforces on a search. */
export interface PublicSearchLimits {
  readonly maxDepth: number;
  readonly maxConditions: number;
  readonly maxInValues: number;
  readonly maxPageSize: number;
  readonly defaultPageSize: number;
  readonly maxResults: number;
  readonly minContainsChars: number;
  readonly maxValueBytes: number;
  readonly maxBodyBytes: number;
}

/** What a visitor can search by: the allow-list and the bounds, served in the description. */
export interface PublicSearchCatalog {
  readonly fields: readonly PublicSearchField[];
  readonly limits: PublicSearchLimits;
}

/** `GET /api/v1/public/gallery`. */
export interface PublicGallery {
  /** `null` for the default title. */
  readonly title: string | null;
  readonly maxAgeDays: number;
  readonly products: readonly PublicSelector[];
  /** Rounded to 0.1°; `null` unless the administrator allows it. */
  readonly station: { readonly latitude: number; readonly longitude: number } | null;
  /** The public search (task 393); absent from a server that has none. */
  readonly search?: PublicSearchCatalog | undefined;
}

/** A condition of a search: a field, an operator and a value (text, list of text, or a pair of times). */
export interface PublicSearchCondition {
  readonly field: string;
  readonly operator: string;
  readonly value: string | readonly string[] | readonly (string | null)[];
}

/** A group of a search: `and` or `or` over conditions and groups. */
export interface PublicSearchGroup {
  readonly op: 'and' | 'or';
  readonly children: readonly PublicSearchNode[];
}

export type PublicSearchNode = PublicSearchCondition | PublicSearchGroup;

/** `POST /api/v1/public/gallery/search`. */
export interface PublicSearchRequest {
  readonly filter?: PublicSearchNode | undefined;
  readonly sort?: 'newest' | 'oldest' | undefined;
  /** From 1. */
  readonly page?: number | undefined;
  readonly pageSize?: number | undefined;
}

/** The answer of the search. */
export interface PublicSearchResult {
  readonly items: readonly PublicProduct[];
  /** Every match, as the server counts them (a search reaches at most `limits.maxResults`). */
  readonly total: number;
  readonly page: number;
  readonly pageSize: number;
  readonly nextPage: number | null;
}

/** One published product image. */
export interface PublicProduct {
  readonly id: string;
  /** The selector it is published under. */
  readonly product: string;
  readonly satellite: string | null;
  readonly channel: string | null;
  readonly region: string | null;
  readonly rule: string | null;
  readonly title: string | null;
  readonly status: string;
  /** UTC, RFC 3339. */
  readonly time: string;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  /** `animation` for the animation an automatic rule made (task 392); absent or `image` for an image. */
  readonly kind?: 'image' | 'animation' | undefined;
  /** An animation: the format of its file, `gif` or `mp4`. */
  readonly format?: string | undefined;
  /** An animation: how long it runs, in milliseconds. */
  readonly durationMs?: number | undefined;
  /** An animation: how many frames it has. */
  readonly frameCount?: number | undefined;
  /** An animation: the size of its file, in octets. */
  readonly sizeBytes?: number | undefined;
}

/** Whether a published product is an animation (task 392). */
export function isAnimation(product: PublicProduct): boolean {
  return product.kind === 'animation';
}

/** `GET /api/v1/public/gallery/products`. */
export interface PublicProductList {
  readonly items: readonly PublicProduct[];
  readonly total: number;
  readonly nextCursor: string | null;
}

/** `GET /api/v1/public/gallery/latest`: the newest product of each published selector. */
export interface PublicLatest {
  readonly items: readonly PublicProduct[];
}

/** The address of the search (task 393). */
export const PUBLIC_SEARCH_PATH = `${PUBLIC_GALLERY_PATH}/search`;
/** The code of a search the server refuses as not valid (`fields[0].field` is the path of the node). */
export const PUBLIC_INVALID_SEARCH_CODE = 'public.invalid_search';

/** The filters of the list. */
export interface PublicProductQuery {
  readonly products?: readonly string[] | undefined;
  readonly regions?: readonly string[] | undefined;
  /** UTC, RFC 3339; narrows the age window, never widens it. */
  readonly from?: string | undefined;
  readonly limit?: number | undefined;
  readonly cursor?: string | undefined;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isTextOrNull(value: unknown): value is string | null {
  return value === null || typeof value === 'string';
}

function isNumberOrNull(value: unknown): value is number | null {
  return value === null || (typeof value === 'number' && Number.isFinite(value));
}

function isSelector(value: unknown): value is PublicSelector {
  return (
    isRecord(value) &&
    typeof value['selector'] === 'string' &&
    (value['kind'] === 'rule' ||
      value['kind'] === 'channel' ||
      value['kind'] === 'title' ||
      value['kind'] === 'animation') &&
    typeof value['value'] === 'string' &&
    (value['name'] === undefined || typeof value['name'] === 'string')
  );
}

function isSearchCatalog(value: unknown): value is PublicSearchCatalog {
  if (!isRecord(value) || !Array.isArray(value['fields']) || !isRecord(value['limits'])) return false;
  const limits = value['limits'];
  return (
    value['fields'].every(
      (f: unknown) =>
        isRecord(f) &&
        typeof f['field'] === 'string' &&
        Array.isArray(f['operators']) &&
        f['operators'].every((o: unknown) => typeof o === 'string') &&
        (f['values'] === undefined || (Array.isArray(f['values']) && f['values'].every((v: unknown) => typeof v === 'string'))),
    ) &&
    ['maxDepth', 'maxConditions', 'maxInValues', 'maxPageSize', 'defaultPageSize', 'maxResults', 'minContainsChars', 'maxValueBytes', 'maxBodyBytes'].every(
      (key) => typeof limits[key] === 'number',
    )
  );
}

export function isPublicGallery(value: unknown): value is PublicGallery {
  if (!isRecord(value)) return false;
  const station = value['station'];
  return (
    (value['search'] === undefined || isSearchCatalog(value['search'])) &&
    isTextOrNull(value['title']) &&
    typeof value['maxAgeDays'] === 'number' &&
    Array.isArray(value['products']) &&
    value['products'].every(isSelector) &&
    (station === null ||
      (isRecord(station) && typeof station['latitude'] === 'number' && typeof station['longitude'] === 'number'))
  );
}

export function isPublicProduct(value: unknown): value is PublicProduct {
  return (
    isRecord(value) &&
    typeof value['id'] === 'string' &&
    typeof value['product'] === 'string' &&
    isTextOrNull(value['satellite']) &&
    isTextOrNull(value['channel']) &&
    isTextOrNull(value['region']) &&
    isTextOrNull(value['rule']) &&
    isTextOrNull(value['title']) &&
    typeof value['status'] === 'string' &&
    typeof value['time'] === 'string' &&
    isNumberOrNull(value['widthPx']) &&
    isNumberOrNull(value['heightPx']) &&
    (value['kind'] === undefined || value['kind'] === 'image' || value['kind'] === 'animation') &&
    (value['format'] === undefined || typeof value['format'] === 'string') &&
    (value['durationMs'] === undefined || typeof value['durationMs'] === 'number') &&
    (value['frameCount'] === undefined || typeof value['frameCount'] === 'number') &&
    (value['sizeBytes'] === undefined || typeof value['sizeBytes'] === 'number')
  );
}

export function isPublicProductList(value: unknown): value is PublicProductList {
  return (
    isRecord(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isPublicProduct) &&
    typeof value['total'] === 'number' &&
    isTextOrNull(value['nextCursor'])
  );
}

export function isPublicSearchResult(value: unknown): value is PublicSearchResult {
  return (
    isRecord(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isPublicProduct) &&
    typeof value['total'] === 'number' &&
    typeof value['page'] === 'number' &&
    typeof value['pageSize'] === 'number' &&
    (value['nextPage'] === null || typeof value['nextPage'] === 'number')
  );
}

export function isPublicLatest(value: unknown): value is PublicLatest {
  return isRecord(value) && Array.isArray(value['items']) && value['items'].every(isPublicProduct);
}

/** The query string of the list (without `?`). */
export function publicProductQuery(query: PublicProductQuery): string {
  const parameters = new URLSearchParams();
  for (const product of query.products ?? []) parameters.append('product', product);
  for (const region of query.regions ?? []) parameters.append('region', region);
  if (query.from !== undefined) parameters.set('from', query.from);
  if (query.limit !== undefined) parameters.set('limit', String(query.limit));
  if (query.cursor !== undefined) parameters.set('cursor', query.cursor);
  return parameters.toString();
}

function productPath(id: string): string {
  return `${PUBLIC_GALLERY_PATH}/products/${encodeURIComponent(id)}`;
}

/** Address of the thumbnail of a published product. */
export function publicThumbnailUrl(id: string): string {
  return `${productPath(id)}/thumbnail`;
}

/** Address of the preview of a published product. */
export function publicPreviewUrl(id: string): string {
  return `${productPath(id)}/preview`;
}

/** Address of the image of a published product in a form a browser shows. */
export function publicImageUrl(id: string): string {
  return `${productPath(id)}/image`;
}

/** Address of the file of a published animation, to play in the page (task 392). */
export function publicAnimationUrl(id: string): string {
  return `${productPath(id)}/animation`;
}

/** Address of the download of a published product. */
export function publicDownloadUrl(id: string): string {
  return `${productPath(id)}/download`;
}

/** Address of the manifest of the zoom tiles of a published product. */
export function publicTilesManifestUrl(id: string): string {
  return `${productPath(id)}/tiles`;
}

/** Address of one zoom tile of a published product. */
export function publicTileUrl(id: string, z: number, x: number, y: number): string {
  for (const part of [z, x, y]) {
    if (!Number.isInteger(part) || part < 0) {
      throw new RangeError('A tile level, column and row are non-negative integers.');
    }
  }
  return `${publicTilesManifestUrl(id)}/${String(z)}/${String(x)}/${String(y)}`;
}

/** The selector of a rule, a channel or a title, as the configuration writes it. */
export function selectorOf(kind: PublicSelectorKind, value: string): string {
  return `${kind}:${value}`;
}

/** The kind and value of a selector; `null` when it is not one. */
export function parseSelector(text: string): { readonly kind: PublicSelectorKind; readonly value: string } | null {
  const at = text.indexOf(':');
  if (at <= 0) return null;
  const kind = text.slice(0, at);
  const value = text.slice(at + 1);
  if (value === '' || (kind !== 'rule' && kind !== 'channel' && kind !== 'title' && kind !== 'animation')) return null;
  return { kind, value };
}

/** Address of the map layers of a published product (the private route's twin, without the station). */
export function publicOverlayUrl(id: string, layers: readonly MapLayerId[], gridStep: number): string {
  const list = canonicalLayers(layers).join(',');
  return `${productPath(id)}/overlay?layers=${list}&gridStep=${String(Math.trunc(gridStep))}`;
}

/** Address of the value and position under one pixel of a published product. */
export function publicPixelUrl(id: string, x: number, y: number): string {
  return `${productPath(id)}/pixel?x=${String(Math.trunc(x))}&y=${String(Math.trunc(y))}`;
}

/** Address of the calibration of the values of a published product. */
export function publicValuesUrl(id: string): string {
  return `${productPath(id)}/values`;
}

/** `GET …/{id}/values`: what turns a count into a physical value; either part is absent when the image has none. */
export interface PublicValues {
  readonly calibration?: ProductCalibration;
  /** A derived version: where its values come from (the source identifier is blank) or why it has none. */
  readonly inherited?: InheritedSources;
}

export function isPublicValues(value: unknown): value is PublicValues {
  return (
    isRecord(value) &&
    (value['calibration'] === undefined || isProductCalibration(value['calibration'])) &&
    (value['inherited'] === undefined || isInheritedSources(value['inherited']))
  );
}
