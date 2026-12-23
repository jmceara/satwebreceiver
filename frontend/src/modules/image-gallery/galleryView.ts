// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The view of the Image Gallery (task 092): the filters, the sort, the grouping, the page and its
 * size. All of it is in the address, so a reload, back and forward, or a copied address restore the
 * same view; only the last sort and grouping are remembered in the browser.
 *
 * The address parameters are a stable contract (docs/modules/swr-image.md#gallery-address): the
 * criteria repeat their name once per value (`satellite=goes-19&satellite=goes-18`), `from` and `to`
 * are UTC days (`YYYY-MM-DD`, `to` included), `timeFrom` and `timeTo` a UTC time of day (`HH:MM`,
 * `timeTo` included up to the end of that minute), `sort`, `order` and `group` name the organization
 * (`group=none` for no grouping). The viewer reads the same names, so its previous and next follow the
 * listing.
 */
import type { GroupKey, ProductFilters, ProductQuery, ProductStatus, SortKey } from '../../api/types';
import { GROUP_KEYS, SORT_KEYS } from '../../api/types';

/** The criteria with a list of values (a multi-select). */
export const FILTER_KEYS = ['satellite', 'channel', 'region', 'type', 'format', 'status', 'rule'] as const;
export type FilterKey = (typeof FILTER_KEYS)[number];

/** Most values one criterion holds; the same limit as the server. */
export const MAX_VALUES = 20;
const MAX_VALUE_LENGTH = 128;
export const STATUSES: readonly ProductStatus[] = ['complete', 'incomplete', 'in_progress', 'unknown', 'reduced'];

export interface GalleryFilters {
  readonly satellite: readonly string[];
  readonly channel: readonly string[];
  readonly region: readonly string[];
  readonly type: readonly string[];
  readonly format: readonly string[];
  readonly status: readonly ProductStatus[];
  /** The rules of automatic enhanced products (task 249). */
  readonly rule: readonly string[];
  /** First UTC day, `YYYY-MM-DD`. */
  readonly from: string | null;
  /** Last UTC day (included), `YYYY-MM-DD`. */
  readonly to: string | null;
  /** First minute of the UTC time of day, `HH:MM`. */
  readonly timeFrom: string | null;
  /** Last minute of the UTC time of day (included), `HH:MM`. */
  readonly timeTo: string | null;
}

export const NO_FILTERS: GalleryFilters = {
  satellite: [],
  channel: [],
  region: [],
  type: [],
  format: [],
  status: [],
  rule: [],
  from: null,
  to: null,
  timeFrom: null,
  timeTo: null,
};

/** How the list is organized: what the browser remembers between visits. */
export interface Organization {
  readonly sort: SortKey;
  readonly order: 'asc' | 'desc';
  readonly group: GroupKey | null;
}

/** The default order of a sort: the newest first for the time, the natural order for the rest. */
export function defaultOrder(sort: SortKey): 'asc' | 'desc' {
  return sort === 'time' ? 'desc' : 'asc';
}

export const DEFAULT_ORGANIZATION: Organization = { sort: 'time', order: 'desc', group: null };

export interface GalleryView extends Organization {
  readonly filters: GalleryFilters;
  readonly page: number;
  readonly size: number;
}

/** Page sizes the person can choose; the first is the default. */
export const PAGE_SIZES: readonly number[] = [24, 48, 96];

// ---- the remembered organization ---------------------------------------------------------------

/** Browser storage key of the sort and grouping (the `swr.` rule of docs/frontend/i18n.md). */
export const ORGANIZATION_STORAGE_KEY = 'swr.gallery.organization';

function isSort(value: unknown): value is SortKey {
  return typeof value === 'string' && (SORT_KEYS as readonly string[]).includes(value);
}

function isGroup(value: unknown): value is GroupKey {
  return typeof value === 'string' && (GROUP_KEYS as readonly string[]).includes(value);
}

/** The remembered organization; the default when nothing, or something unusable, is stored. */
export function readOrganization(): Organization {
  try {
    const stored: unknown = JSON.parse(window.localStorage.getItem(ORGANIZATION_STORAGE_KEY) ?? 'null');
    if (typeof stored !== 'object' || stored === null) return DEFAULT_ORGANIZATION;
    const record = stored as Record<string, unknown>;
    const sort = isSort(record['sort']) ? record['sort'] : DEFAULT_ORGANIZATION.sort;
    const order = record['order'] === 'asc' || record['order'] === 'desc' ? record['order'] : defaultOrder(sort);
    return { sort, order, group: isGroup(record['group']) ? record['group'] : null };
  } catch {
    // Storage blocked or damaged: the default.
    return DEFAULT_ORGANIZATION;
  }
}

export function saveOrganization(organization: Organization): void {
  try {
    window.localStorage.setItem(ORGANIZATION_STORAGE_KEY, JSON.stringify(organization));
  } catch {
    // Storage blocked: the choice lasts for this page only.
  }
}

// ---- the address -------------------------------------------------------------------------------

function positive(value: string | null): number | null {
  if (value === null || !/^\d{1,7}$/.test(value)) return null;
  const n = Number(value);
  return n >= 1 ? n : null;
}

function plainText(value: string): boolean {
  // eslint-disable-next-line no-control-regex -- control characters are what is refused
  return value.length > 0 && value.length <= MAX_VALUE_LENGTH && !/[\u0000-\u001f\u007f]/.test(value);
}

function values(params: URLSearchParams, key: FilterKey): string[] {
  const found: string[] = [];
  for (const value of params.getAll(key)) {
    if (plainText(value) && !found.includes(value) && found.length < MAX_VALUES) found.push(value);
  }
  return found;
}

/** `YYYY-MM-DD` that is a real day, or `null`. */
export function validDay(value: string | null): string | null {
  if (value === null || !/^\d{4}-\d{2}-\d{2}$/.test(value)) return null;
  const date = new Date(`${value}T00:00:00Z`);
  return Number.isNaN(date.getTime()) || date.toISOString().slice(0, 10) !== value ? null : value;
}

/** `HH:MM` from 00:00 to 23:59, or `null`. */
export function validTime(value: string | null): string | null {
  return value !== null && /^([01]\d|2[0-3]):[0-5]\d$/.test(value) ? value : null;
}

/** The filters of an address; whatever is not valid is left out, and a reversed range keeps its start only. */
export function parseFilters(params: URLSearchParams): GalleryFilters {
  const from = validDay(params.get('from'));
  const to = validDay(params.get('to'));
  const timeFrom = validTime(params.get('timeFrom'));
  const timeTo = validTime(params.get('timeTo'));
  return {
    satellite: values(params, 'satellite'),
    channel: values(params, 'channel'),
    region: values(params, 'region'),
    type: values(params, 'type'),
    format: values(params, 'format'),
    status: values(params, 'status').filter((s): s is ProductStatus => (STATUSES as readonly string[]).includes(s)),
    rule: values(params, 'rule'),
    from,
    to: from !== null && to !== null && to < from ? null : to,
    timeFrom,
    timeTo: timeFrom !== null && timeTo !== null && timeTo < timeFrom ? null : timeTo,
  };
}

/** Whether the address says how to organize the list (otherwise the remembered organization applies). */
export function hasOrganization(params: URLSearchParams): boolean {
  return params.has('sort') || params.has('order') || params.has('group');
}

/** The organization of an address; without one, the `remembered` one. */
export function parseOrganization(params: URLSearchParams, remembered: Organization): Organization {
  if (!hasOrganization(params)) return remembered;
  const sortParam = params.get('sort');
  const sort = isSort(sortParam) ? sortParam : DEFAULT_ORGANIZATION.sort;
  const orderParam = params.get('order');
  const groupParam = params.get('group');
  return {
    sort,
    order: orderParam === 'asc' || orderParam === 'desc' ? orderParam : defaultOrder(sort),
    group: isGroup(groupParam) ? groupParam : null,
  };
}

/** The view an address describes. */
export function parseView(params: URLSearchParams, remembered: Organization): GalleryView {
  const sizeParam = positive(params.get('size'));
  const size = sizeParam !== null && PAGE_SIZES.includes(sizeParam) ? sizeParam : (PAGE_SIZES[0] ?? 24);
  return {
    ...parseOrganization(params, remembered),
    filters: parseFilters(params),
    page: positive(params.get('page')) ?? 1,
    size,
  };
}

/** How many filters are active: one per value, one per date or time bound. */
export function activeFilterCount(filters: GalleryFilters): number {
  const bounds = [filters.from, filters.to, filters.timeFrom, filters.timeTo].filter((v) => v !== null).length;
  return FILTER_KEYS.reduce((sum, key) => sum + filters[key].length, bounds);
}

function appendFilters(params: URLSearchParams, filters: GalleryFilters): void {
  for (const key of FILTER_KEYS) for (const value of filters[key]) params.append(key, value);
  for (const key of ['from', 'to', 'timeFrom', 'timeTo'] as const) {
    const value = filters[key];
    if (value !== null) params.set(key, value);
  }
}

function isDefaultOrganization(o: Organization): boolean {
  return o.sort === 'time' && o.order === 'desc' && o.group === null;
}

/**
 * The address of a view. The organization is written when `explicit` says so, or when it is not the
 * default; the page and size come first.
 */
export function viewParams(view: GalleryView, explicit: boolean): URLSearchParams {
  const params = new URLSearchParams();
  params.set('page', String(view.page));
  params.set('size', String(view.size));
  appendFilters(params, view.filters);
  if (explicit || !isDefaultOrganization(view)) {
    params.set('sort', view.sort);
    params.set('order', view.order);
    params.set('group', view.group ?? 'none');
  }
  return params;
}

/**
 * The listing of a view for the viewer (and the neighbors): the filters and the organization, never
 * the page. Written only where it is not the default, so a plain gallery gives a plain address.
 */
export function listingSearch(view: GalleryView): URLSearchParams {
  const params = new URLSearchParams();
  appendFilters(params, view.filters);
  if (!isDefaultOrganization(view)) {
    params.set('sort', view.sort);
    params.set('order', view.order);
    params.set('group', view.group ?? 'none');
  }
  return params;
}

// ---- the API -----------------------------------------------------------------------------------

function nextDay(day: string): string {
  const date = new Date(`${day}T00:00:00Z`);
  date.setUTCDate(date.getUTCDate() + 1);
  return date.toISOString().slice(0, 10);
}

/** The filters in the words of the API: the days become UTC instants (`to` is the start of the day after). */
export function apiFilters(filters: GalleryFilters): ProductFilters {
  return {
    ...(filters.satellite.length > 0 && { satellite: filters.satellite }),
    ...(filters.channel.length > 0 && { channel: filters.channel }),
    ...(filters.region.length > 0 && { region: filters.region }),
    ...(filters.type.length > 0 && { type: filters.type }),
    ...(filters.format.length > 0 && { format: filters.format }),
    ...(filters.status.length > 0 && { status: filters.status }),
    ...(filters.rule.length > 0 && { rule: filters.rule }),
    ...(filters.from !== null && { from: `${filters.from}T00:00:00Z` }),
    ...(filters.to !== null && { to: `${nextDay(filters.to)}T00:00:00Z` }),
    ...(filters.timeFrom !== null && { timeFrom: filters.timeFrom }),
    ...(filters.timeTo !== null && { timeTo: filters.timeTo }),
  };
}

/** The organization in the words of the API: only what is not the server default. */
export function apiOrganization(o: Organization): Pick<ProductQuery, 'sort' | 'order' | 'group'> {
  return {
    ...(o.sort !== 'time' && { sort: o.sort }),
    ...(o.order !== defaultOrder(o.sort) && { order: o.order }),
    ...(o.group !== null && { group: o.group }),
  };
}

/** The same filters, as the parameters of the API, for the neighbors of the viewer. */
export function apiListingParams(params: URLSearchParams): URLSearchParams {
  const view = parseView(params, DEFAULT_ORGANIZATION);
  const listing = new URLSearchParams();
  listing.set('media', 'image');
  const filters = apiFilters(view.filters);
  for (const key of FILTER_KEYS) for (const value of filters[key] ?? []) listing.append(key, value);
  for (const key of ['from', 'to', 'timeFrom', 'timeTo'] as const) {
    const value = filters[key];
    if (value !== undefined) listing.set(key, value);
  }
  // What the address says about the organization is passed as it says it (the server's defaults are
  // the same as the gallery's), so a listing is the same whichever way it was written.
  if (hasOrganization(params)) {
    listing.set('sort', view.sort);
    listing.set('order', view.order);
    if (view.group !== null) listing.set('group', view.group);
  }
  return listing;
}

/**
 * The parameters of a gallery address that a viewer address carries (`page`, `size`, the filters and
 * the organization, nothing else), to lead back to the same view of the gallery. The organization is
 * kept as the address had it.
 */
export function galleryParams(params: URLSearchParams): URLSearchParams {
  const kept = new URLSearchParams();
  const page = positive(params.get('page'));
  const size = positive(params.get('size'));
  if (page !== null) kept.set('page', String(page));
  if (size !== null) kept.set('size', String(size));
  appendFilters(kept, parseFilters(params));
  if (hasOrganization(params)) {
    const organization = parseOrganization(params, DEFAULT_ORGANIZATION);
    kept.set('sort', organization.sort);
    kept.set('order', organization.order);
    kept.set('group', organization.group ?? 'none');
  }
  return kept;
}
