// SPDX-License-Identifier: GPL-3.0-or-later

import type { EntriesJson } from './sdrEntry';

/** The values of `images.watermark` (ADR-043); the station's limits are in `docs/operations/configuration.md`. */
export const WATERMARK_SCOPES = ['off', 'publicGallery', 'exports', 'all'] as const;
export type WatermarkScope = (typeof WATERMARK_SCOPES)[number];
export const WATERMARK_MODES = ['text', 'textAndLogo', 'logo'] as const;
export type WatermarkMode = (typeof WATERMARK_MODES)[number];
export const WATERMARK_FONTS = ['sora', 'jetbrainsMono'] as const;
export const WATERMARK_FIELDS = ['station', 'satellite', 'product', 'channel', 'region', 'time'] as const;
export const WATERMARK_ALIGNS = ['left', 'center', 'right'] as const;
export const WATERMARK_LOGO_POSITIONS = ['left', 'right', 'above', 'below'] as const;
export const WATERMARK_ANCHORS = [
  'topLeft',
  'top',
  'topRight',
  'left',
  'center',
  'right',
  'bottomLeft',
  'bottom',
  'bottomRight',
] as const;
export type WatermarkAnchor = (typeof WATERMARK_ANCHORS)[number];

export const MAX_TEXT_CHARS = 200;
export const MAX_TEXT_LINES = 5;
export const MIN_OPACITY = 0.05;

/** The default of the station (`Watermark::default`): a draft that has no value takes it. */
export const DEFAULT_WATERMARK = {
  scope: 'off',
  mode: 'text',
  text: {
    content: '',
    font: 'sora',
    bold: true,
    size: 0,
    colour: '#ffffff',
    opacity: 0.8,
    align: 'center',
    wrap: true,
    outline: { enabled: false, width: 0.05, colour: '#000000' },
  },
  shadow: { enabled: true, offsetX: 0.05, offsetY: 0.05, blur: 0.1, colour: '#000000', opacity: 0.6 },
  logo: { file: '', scale: 1, opacity: 1, position: 'left', spacing: 0.4 },
  placement: { x: 0.66, y: 0.91, width: 0.32, height: 0.07, anchor: 'bottomRight', margin: 0.01 },
  repeat: { enabled: false, gap: 0.1 },
} as const;

type Json = Record<string, unknown>;

const record = (value: unknown): Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Json) : {};

/** The part of `value` at `path`, an object (empty when there is none). */
export function partOf(value: EntriesJson, ...path: readonly string[]): Json {
  let current: unknown = value;
  for (const key of path) current = record(current)[key];
  return record(current);
}

/** `value` with `path` set to `next`, the objects on the way copied. */
export function setIn(value: EntriesJson, path: readonly string[], next: unknown): EntriesJson {
  const [key, ...rest] = path;
  if (key === undefined) return value;
  if (rest.length === 0) return { ...value, [key]: next };
  return { ...value, [key]: setIn(record(value[key]), rest, next) };
}

/** A text member of `part`, or its default. */
export function textAt(part: Json, key: string, fallback: string): string {
  const value = part[key];
  return typeof value === 'string' ? value : fallback;
}

/** A number member of `part`, or its default. */
export function numberAt(part: Json, key: string, fallback: number): number {
  const value = part[key];
  return typeof value === 'number' && Number.isFinite(value) ? value : fallback;
}

/** A flag member of `part`, or its default. */
export function flagAt(part: Json, key: string, fallback: boolean): boolean {
  const value = part[key];
  return typeof value === 'boolean' ? value : fallback;
}

/** A choice member of `part`: one of `allowed`, or the default. */
export function choiceAt<T extends string>(part: Json, key: string, allowed: readonly T[], fallback: T): T {
  const value = part[key];
  return typeof value === 'string' && (allowed as readonly string[]).includes(value) ? (value as T) : fallback;
}

/** `text` with the field `{name}` put at `at` (a selection replaces what it covers); also where the caret goes next. */
export function insertField(text: string, name: string, start: number, end: number): { text: string; caret: number } {
  const token = `{${name}}`;
  const from = Math.min(Math.max(start, 0), text.length);
  const to = Math.min(Math.max(end, from), text.length);
  return { text: text.slice(0, from) + token + text.slice(to), caret: from + token.length };
}

/** Lines of a text, as the station counts them. */
export function lineCount(text: string): number {
  return text === '' ? 0 : text.split('\n').length;
}

/** `#rrggbb`, lower case. */
export const isColour = (text: string): boolean => /^#[0-9a-f]{6}$/i.test(text);

/** The text of a percentage (`0.32` → `32`), with at most one decimal. */
export const toPercent = (fraction: number): string => String(Math.round(fraction * 1000) / 10);

/** The fraction of a text typed as a percentage; `null` when it is not a number. */
export function fromPercent(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (!/^-?\d+(\.\d+)?$/.test(trimmed)) return null;
  return Math.round(Number(trimmed) * 10) / 1000;
}

/** Whether a mark of this mode draws the text / the logo. */
export const drawsText = (mode: WatermarkMode): boolean => mode !== 'logo';
export const drawsLogo = (mode: WatermarkMode): boolean => mode !== 'text';
