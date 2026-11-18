// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The address of the Image Enhancement screen (task 096): `/image-enhancement?product=<id>`, plus the gallery
 * parameters (`page`, `size`, filters, organization) which only lead back to the same gallery view. The chain
 * being edited is not in the address: it is a draft, and what the operator keeps is stored as a derived version.
 */
import { galleryParams } from '../image-gallery/galleryView';

/** Where the screen is. */
export const ENHANCEMENT_PATH = '/image-enhancement';

/** A product identifier as the server writes it. */
export const IDENTIFIER = /^[0-9a-f]{32}$/;

/** The address of the enhancement of a product; `context` brings the gallery parameters along. */
export function enhancementLink(context: URLSearchParams, product: string): { pathname: string; search: string } {
  const next = galleryParams(context);
  next.set('product', product);
  return { pathname: ENHANCEMENT_PATH, search: `?${next.toString()}` };
}
