// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The listing the viewer was opened from, carried in its address (tasks 091 and 092): the filters, the
 * sort and the grouping of the gallery, with `page` and `size` to lead back to it. Reloading the viewer, or
 * going back and forward, restores the same image with the same neighbors.
 */
import { apiListingParams } from '../image-gallery/galleryView';

/**
 * The parameters of the neighbor query: the gallery lists images, plus the filters and the
 * organization in the address (the names of the gallery address, see `galleryView.ts`; the days of
 * the date range become UTC instants for the API).
 */
export function listingParams(params: URLSearchParams): URLSearchParams {
  return apiListingParams(params);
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
