// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What defines a comparison (task 172): the two products and the mode, kept in the address so a
 * reload, back and forward or a copied address restore the same comparison. The gallery parameters
 * (`page`, `size`, filters, organization) travel too, so the way back leads to the same gallery view.
 * Pure functions; the page, the gallery and the picker share them.
 *
 * Address: `/image-comparison?a=<id>&b=<id>&mode=side|swipe|alternate|fade[&sync=off][&opacity=NN]` (docs/modules/swr-image.md).
 */
import { galleryParams } from '../image-gallery/galleryView';

/** Where the comparison screen is. */
export const COMPARISON_PATH = '/image-comparison';

export const COMPARE_MODES = ['side', 'swipe', 'alternate', 'fade'] as const;
export type CompareMode = (typeof COMPARE_MODES)[number];
export const DEFAULT_MODE: CompareMode = 'side';
/** The opacity of image B over image A in the fade mode, in percent, when the address says none. */
export const DEFAULT_OPACITY = 50;

/** A product identifier as the server writes it. */
export const IDENTIFIER = /^[0-9a-f]{32}$/;

/** The most images a selection holds today; the comparator itself takes a list (task 190 may need more). */
export const SELECTION_LIMIT = 2;

/** The state of a comparison as the address holds it; an identifier is `null` when it is absent. */
export interface ComparisonParams {
  readonly a: string | null;
  readonly b: string | null;
  readonly mode: CompareMode;
  /** Zoom and pan are linked between the two images (side by side). */
  readonly sync: boolean;
  /** Fade: how opaque image B is over image A, 0 to 100 percent. */
  readonly opacity: number;
}

/** A percent of the address: a whole number from 0 to 100; anything else is the default. */
function parseOpacity(text: string | null): number {
  if (text === null || !/^\d{1,3}$/.test(text)) return DEFAULT_OPACITY;
  const value = Number(text);
  return value <= 100 ? value : DEFAULT_OPACITY;
}

export function parseComparison(params: URLSearchParams): ComparisonParams {
  const mode = params.get('mode');
  return {
    a: params.get('a'),
    b: params.get('b'),
    mode: COMPARE_MODES.find((candidate) => candidate === mode) ?? DEFAULT_MODE,
    sync: params.get('sync') !== 'off',
    opacity: parseOpacity(params.get('opacity')),
  };
}

/** The query string of a comparison; `context` brings the gallery parameters along. The opacity is written only when it is not the default. */
export function comparisonSearch(
  context: URLSearchParams,
  state: Omit<ComparisonParams, 'opacity'> & { readonly opacity?: number | undefined },
): string {
  const next = galleryParams(context);
  if (state.a !== null) next.set('a', state.a);
  if (state.b !== null) next.set('b', state.b);
  if (state.mode !== DEFAULT_MODE) next.set('mode', state.mode);
  if (!state.sync) next.set('sync', 'off');
  if (state.opacity !== undefined && state.opacity !== DEFAULT_OPACITY) next.set('opacity', String(state.opacity));
  return `?${next.toString()}`;
}

/** The address of the comparison of two products. */
export function comparisonLink(context: URLSearchParams, a: string, b: string): { pathname: string; search: string } {
  return { pathname: COMPARISON_PATH, search: comparisonSearch(context, { a, b, mode: DEFAULT_MODE, sync: true }) };
}

export interface PixelSize {
  readonly width: number | null;
  readonly height: number | null;
}

/** Whether every image has the same known pixel dimensions: only then are the overlay modes offered. */
export function sameDimensions(images: readonly PixelSize[]): boolean {
  const [first, ...rest] = images;
  if (first === undefined || first.width === null || first.height === null) return false;
  return rest.every((image) => image.width === first.width && image.height === first.height);
}
