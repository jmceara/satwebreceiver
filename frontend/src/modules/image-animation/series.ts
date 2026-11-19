// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What defines an animation (task 221): the product (satellite, product kind, channel and region), the
 * time range and the playback options, kept in the address so that a reload or a copied address
 * restores the same animation. Pure functions; the page and the tests share them.
 */
import type { LatestProduct } from '../../api/types';

/** The ranges the person can pick. `custom` uses `from` and `to`. */
export const RANGES = ['today-utc', 'today-local', '3h', '6h', '12h', '24h', 'custom'] as const;
export type RangeId = (typeof RANGES)[number];

export const PLAYBACK_MODES = ['loop', 'rock'] as const;
export type PlaybackMode = (typeof PLAYBACK_MODES)[number];

export const MIN_FPS = 1;
export const MAX_FPS = 20;
export const DEFAULT_FPS = 6;
/** The longest range the server answers, in milliseconds. */
export const MAX_RANGE_MS = 7 * 24 * 3_600_000;
/** Where the module is. */
export const ANIMATION_PATH = '/image-animation';

/** The state of an animation as the address holds it. A `null` channel or region is a product that has none. */
export interface AnimationParams {
  readonly satellite: string | null;
  readonly productType: string | null;
  readonly channel: string | null;
  readonly region: string | null;
  readonly range: RangeId;
  /** UTC, `YYYY-MM-DDTHH:MM:SSZ`; only for `custom`. */
  readonly from: string | null;
  readonly to: string | null;
  readonly fps: number;
  readonly mode: PlaybackMode;
}

const CUSTOM_TIME = /^(\d{4})-(\d{2})-(\d{2})T(\d{2}):(\d{2})(?::(\d{2}))?Z$/;

/** A UTC time of the address (`2026-11-16T00:00:00Z`, seconds optional) as a date; `null` when it is not one. */
export function parseCustomTime(text: string | null): Date | null {
  if (text === null) return null;
  const match = CUSTOM_TIME.exec(text);
  if (match === null) return null;
  const [, year, month, day, hour, minute, second] = match;
  const parts = [year, month, day, hour, minute, second ?? '0'].map(Number);
  const [y = 0, mo = 1, d = 1, h = 0, mi = 0, s = 0] = parts;
  const date = new Date(Date.UTC(y, mo - 1, d, h, mi, s));
  const valid =
    date.getUTCFullYear() === y &&
    date.getUTCMonth() === mo - 1 &&
    date.getUTCDate() === d &&
    date.getUTCHours() === h &&
    date.getUTCMinutes() === mi &&
    date.getUTCSeconds() === s;
  return valid ? date : null;
}

/** A moment in the form the address and the server use: UTC, to the second. */
export function toApiTime(date: Date): string {
  return date.toISOString().replace(/\.\d{3}Z$/, 'Z');
}

function textOf(search: URLSearchParams, name: string): string | null {
  const value = search.get(name);
  return value === null || value === '' ? null : value;
}

function isRange(value: string | null): value is RangeId {
  return RANGES.some((range) => range === value);
}

function isMode(value: string | null): value is PlaybackMode {
  return PLAYBACK_MODES.some((mode) => mode === value);
}

/** The animation an address describes; what it does not say, or says wrongly, takes the default. */
export function parseParams(search: URLSearchParams): AnimationParams {
  const range = search.get('range');
  const fps = Number(search.get('fps') ?? DEFAULT_FPS);
  const mode = search.get('mode');
  return {
    satellite: textOf(search, 'satellite'),
    productType: textOf(search, 'productType'),
    channel: textOf(search, 'channel'),
    region: textOf(search, 'region'),
    range: isRange(range) ? range : 'today-utc',
    from: textOf(search, 'from'),
    to: textOf(search, 'to'),
    fps: Number.isInteger(fps) && fps >= MIN_FPS && fps <= MAX_FPS ? fps : DEFAULT_FPS,
    mode: isMode(mode) ? mode : 'loop',
  };
}

/** The address of an animation: the parameters that are not the default and, for `custom`, the times. */
export function toSearchParams(params: AnimationParams): URLSearchParams {
  const search = new URLSearchParams();
  if (params.satellite !== null) search.set('satellite', params.satellite);
  if (params.productType !== null) search.set('productType', params.productType);
  if (params.channel !== null) search.set('channel', params.channel);
  if (params.region !== null) search.set('region', params.region);
  search.set('range', params.range);
  if (params.range === 'custom') {
    if (params.from !== null) search.set('from', params.from);
    if (params.to !== null) search.set('to', params.to);
  }
  if (params.fps !== DEFAULT_FPS) search.set('fps', String(params.fps));
  if (params.mode !== 'loop') search.set('mode', params.mode);
  return search;
}

/**
 * What separates the product type from the rule in the kind of an animation (task 249): the outputs of each rule of
 * automatic enhanced products are a product line of their own, `enhanced#fc` for the rule `fc`.
 */
export const RULE_SEPARATOR = '#';

/** The kind of a product in an animation: its product type, or its product type and its rule. */
export function kindKey(product: { readonly productType: string; readonly rule?: string | undefined }): string {
  return product.rule === undefined ? product.productType : `${product.productType}${RULE_SEPARATOR}${product.rule}`;
}

/** The product type and the rule (`null`: none) of the kind of an animation. */
export function splitKind(kind: string): { readonly productType: string; readonly rule: string | null } {
  const at = kind.indexOf(RULE_SEPARATOR);
  return at < 0 ? { productType: kind, rule: null } : { productType: kind.slice(0, at), rule: kind.slice(at + 1) };
}

/** The address query of the animation of a product over today (UTC): what the "Animate" actions link to. */
export function animationSearch(
  product: Pick<LatestProduct, 'satellite' | 'productType' | 'channel' | 'region' | 'rule'>,
): string {
  const search = toSearchParams({
    satellite: product.satellite,
    productType: kindKey(product),
    channel: product.channel,
    region: product.region,
    range: 'today-utc',
    from: null,
    to: null,
    fps: DEFAULT_FPS,
    mode: 'loop',
  });
  return `?${search.toString()}`;
}

export type RangeResult =
  | { readonly ok: true; readonly from: Date; readonly to: Date }
  | { readonly ok: false; readonly reason: 'incomplete' | 'order' | 'tooLong' };

const HOURS: Readonly<Partial<Record<RangeId, number>>> = { '3h': 3, '6h': 6, '12h': 12, '24h': 24 };

/**
 * The interval of a range at `now`: today runs from 00:00 in the chosen zone to now, the others end
 * at now, a custom one is what the address says. The end is rounded up to the next whole second, so
 * an image of the current second is part of the interval (the end is excluded by the server).
 */
export function resolveRange(params: Pick<AnimationParams, 'range' | 'from' | 'to'>, now: Date): RangeResult {
  const end = new Date(Math.floor(now.getTime() / 1000) * 1000 + 1000);
  switch (params.range) {
    case 'today-utc':
      return { ok: true, from: new Date(Date.UTC(now.getUTCFullYear(), now.getUTCMonth(), now.getUTCDate())), to: end };
    case 'today-local':
      return { ok: true, from: new Date(now.getFullYear(), now.getMonth(), now.getDate()), to: end };
    case 'custom': {
      const from = parseCustomTime(params.from);
      const to = parseCustomTime(params.to);
      if (from === null || to === null) return { ok: false, reason: 'incomplete' };
      if (to.getTime() <= from.getTime()) return { ok: false, reason: 'order' };
      if (to.getTime() - from.getTime() > MAX_RANGE_MS) return { ok: false, reason: 'tooLong' };
      return { ok: true, from, to };
    }
    default: {
      const hours = HOURS[params.range] ?? 24;
      return { ok: true, from: new Date(end.getTime() - hours * 3_600_000), to: end };
    }
  }
}

/** One kind, channel and region the station has an image of. */
export interface Selection {
  readonly productType: string;
  readonly channel: string | null;
  readonly region: string | null;
}

function sameValue(a: string | null, b: string | null): boolean {
  return a === b;
}

/** The distinct values of a list, in the order of its first appearance. */
function distinct<T>(values: readonly T[]): readonly T[] {
  return values.filter((value, position) => values.indexOf(value) === position);
}

/** The product kinds of the products (a rule of automatic enhanced products is a kind of its own, task 249). */
export function kindsOf(items: readonly LatestProduct[]): readonly string[] {
  return distinct(items.map(kindKey));
}

/** The channels the products of a kind have (`null`: none). */
export function channelsOf(items: readonly LatestProduct[], productType: string): readonly (string | null)[] {
  return distinct(items.filter((item) => kindKey(item) === productType).map((item) => item.channel));
}

/** The regions the products of a kind and channel have (`null`: none). */
export function regionsOf(
  items: readonly LatestProduct[],
  productType: string,
  channel: string | null,
): readonly (string | null)[] {
  return distinct(
    items
      .filter((item) => kindKey(item) === productType && sameValue(item.channel, channel))
      .map((item) => item.region),
  );
}

/**
 * The product to animate for what the address asks for: exactly that when the station has images of
 * it, else the first region of the channel asked for, else the first channel and region of the kind,
 * else the first product. `null` when
 * there is no product at all.
 */
export function resolveSelection(
  items: readonly LatestProduct[],
  wanted: { readonly productType: string | null; readonly channel: string | null; readonly region: string | null },
): Selection | null {
  const first = items[0];
  if (first === undefined) return null;
  const exact = items.find(
    (item) =>
      kindKey(item) === wanted.productType &&
      sameValue(item.channel, wanted.channel) &&
      sameValue(item.region, wanted.region),
  );
  const ofChannel = items.find(
    (item) => kindKey(item) === wanted.productType && sameValue(item.channel, wanted.channel),
  );
  const ofKind = items.find((item) => kindKey(item) === wanted.productType);
  const chosen = exact ?? ofChannel ?? ofKind ?? first;
  return { productType: kindKey(chosen), channel: chosen.channel, region: chosen.region };
}

/** The positions, in `0..frames.length`, at which the gaps of a series lie: before the frame that follows the gap. */
export function gapBoundaries(
  frames: readonly { readonly time: string }[],
  gaps: readonly { readonly from: string; readonly to: string }[],
): readonly number[] {
  const times = frames.map((frame) => Date.parse(frame.time));
  return gaps.map((gap) => {
    const next = times.findIndex((time) => time === Date.parse(gap.to));
    return next >= 0 ? next : times.length;
  });
}
