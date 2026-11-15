// SPDX-License-Identifier: GPL-3.0-or-later

import type { QualityBandRequest } from '../../api/types';
import type { Marker, NamedMarker } from './markers';

/** The band of the signal quality: what the operator chooses, pure and independent of rendering. */

/** Width of the band when the operator has not chosen one, hertz. */
export const DEFAULT_BAND_WIDTH_HZ = 100_000;
/** Narrowest width the form accepts, hertz (the server needs at least three FFT bins). */
export const MIN_BAND_WIDTH_HZ = 1_000;
/** Widest width the form accepts, hertz. */
export const MAX_BAND_WIDTH_HZ = 20_000_000;

/** Where the center of the band comes from. */
export type BandSource =
  | { readonly kind: 'markers' }
  | { readonly kind: 'profile'; readonly index: number }
  | { readonly kind: 'custom' };

/** The band between two markers: centered between them, as wide as their distance. `null` unless both are placed apart. */
export function bandBetweenMarkers(markers: readonly Marker[]): QualityBandRequest | null {
  const a = markers.find((marker) => marker.id === 'A');
  const b = markers.find((marker) => marker.id === 'B');
  if (a === undefined || b === undefined) return null;
  const bandwidthHz = Math.abs(b.frequencyHz - a.frequencyHz);
  if (bandwidthHz <= 0) return null;
  return { centerHz: (a.frequencyHz + b.frequencyHz) / 2, bandwidthHz };
}

/** A band of `bandwidthHz` around `centerHz`; `null` for a center or width that is not a positive number. */
export function bandAround(centerHz: number | null, bandwidthHz: number | null): QualityBandRequest | null {
  if (centerHz === null || bandwidthHz === null) return null;
  if (!Number.isFinite(centerHz) || !Number.isFinite(bandwidthHz) || centerHz <= 0 || bandwidthHz <= 0) return null;
  return { centerHz, bandwidthHz };
}

/**
 * The band a source gives. The profile and custom sources take the width from the operator (a satellite
 * profile names the downlink frequency, not the width of the signal); the markers give both.
 */
export function bandFor(
  source: BandSource,
  markers: readonly Marker[],
  profile: readonly NamedMarker[],
  customCenterHz: number | null,
  widthHz: number | null,
): QualityBandRequest | null {
  switch (source.kind) {
    case 'markers':
      return bandBetweenMarkers(markers);
    case 'profile':
      return bandAround(profile[source.index]?.frequencyHz ?? null, widthHz);
    case 'custom':
      return bandAround(customCenterHz, widthHz);
  }
}

/** Reads a number typed by the operator; `null` for an empty or invalid text. The decimal separator may be a comma. */
export function parseNumber(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (trimmed === '') return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

/** Whether a width is one the form accepts. */
export function widthAccepted(widthHz: number | null): widthHz is number {
  return widthHz !== null && widthHz >= MIN_BAND_WIDTH_HZ && widthHz <= MAX_BAND_WIDTH_HZ;
}
