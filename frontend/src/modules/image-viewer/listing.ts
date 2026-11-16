// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The listing the viewer was opened from, carried in its address (task 091): the filters and the sort
 * of the product list, with `page` and `size` to lead back to the gallery. Reloading the viewer, or
 * going back and forward, restores the same image with the same neighbors.
 */

/** The parameters of the product list that make up the listing (the same names, validated by the server). */
export const LISTING_KEYS: readonly string[] = [
  'satellite',
  'channel',
  'region',
  'type',
  'format',
  'status',
  'from',
  'to',
  'sort',
  'order',
];

/** The parameters of the neighbor query: the gallery lists images, plus the filters and sort in the address. */
export function listingParams(params: URLSearchParams): URLSearchParams {
  const listing = new URLSearchParams();
  listing.set('media', 'image');
  for (const key of LISTING_KEYS) {
    const value = params.get(key);
    if (value !== null && value !== '') listing.set(key, value);
  }
  return listing;
}

/** A positive whole number, or `null`. */
function positive(value: string | null): number | null {
  if (value === null || !/^\d{1,7}$/.test(value)) return null;
  const n = Number(value);
  return n >= 1 ? n : null;
}

/** The gallery page that holds the item at `position` (from 1) for pages of `size`. */
export function pageOf(position: number, size: number): number {
  return Math.max(1, Math.ceil(position / size));
}

/**
 * The query string of the viewer for another product of the same listing. `position` is the place of
 * that product in the listing: the `page` is set to the gallery page that holds it, so the way back to
 * the gallery leads to the right page even across a page boundary.
 */
export function viewerSearch(current: URLSearchParams, id: string, position: number): string {
  const next = new URLSearchParams(current);
  next.set('product', id);
  const size = positive(current.get('size'));
  if (size !== null) next.set('page', String(pageOf(position, size)));
  return `?${next.toString()}`;
}
