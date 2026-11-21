// SPDX-License-Identifier: GPL-3.0-or-later

import type { PipelineList, SatelliteList } from '../../api/types';
import { binFrequencyHz, binLevelDb, type SpectrumFrame } from '../../api/spectrumFrame';
import { findPeaks, type Peak } from './peakHold';

/** Frequency markers over the spectrum and the waterfall; pure, independent of rendering. */

export type MarkerId = 'A' | 'B';
export const MARKER_IDS: readonly MarkerId[] = ['A', 'B'];

/** A marker the operator placed. */
export interface Marker {
  readonly id: MarkerId;
  readonly frequencyHz: number;
}

/** A fixed, named marker (for example the expected downlink of a satellite profile). */
export interface NamedMarker {
  readonly name: string;
  readonly frequencyHz: number;
}

/**
 * The named markers of the profile selected for a pipeline (the first configured selection): one per
 * transmission, at its effective frequency (an operator override applies). None without a selection.
 */
export function profileMarkersOf(list: SatelliteList | null): NamedMarker[] {
  const selection = list?.selections.find((entry) => entry.source === 'configured' && entry.profileId !== null);
  const view = list?.profiles.find((entry) => entry.profile.id === selection?.profileId);
  if (view === undefined) return [];
  return view.effectiveTransmissions.map((tx) => ({
    name: view.effectiveTransmissions.length > 1 ? `${view.profile.name} ${tx.id}` : view.profile.name,
    frequencyHz: tx.frequencyHz,
  }));
}

/** The reception that reads a receiver now: its name, its satellite and the downlinks of that satellite. */
export interface RunningReception {
  readonly name: string;
  /** The satellite profile name, or null when the reception names none or the profile is not loaded. */
  readonly satellite: string | null;
  readonly markers: readonly NamedMarker[];
}

/**
 * The reception that reads a receiver (the pipeline instance the device names as its owner, else a running instance
 * whose source is the receiver), with the downlinks of its satellite profile as named markers: while a reception
 * receives, its satellite is the one shown, whatever the Satellite Manager selection. An instance in a warning state
 * still receives, so the owner decides, not the state.
 */
export function runningReceptionOf(
  pipelines: PipelineList | null,
  satellites: SatelliteList | null,
  deviceId: string,
  owner: string | null = null,
): RunningReception | null {
  const instances = pipelines?.instances ?? [];
  const instance =
    (owner === null ? undefined : instances.find((entry) => entry.name === owner)) ??
    instances.find((entry) => entry.source === deviceId && entry.state.name === 'Running');
  if (instance === undefined) return null;
  const view =
    instance.satellite === null ? undefined : satellites?.profiles.find((entry) => entry.profile.id === instance.satellite);
  if (view === undefined) return { name: instance.name, satellite: null, markers: [] };
  return {
    name: instance.name,
    satellite: view.profile.name,
    markers: view.effectiveTransmissions.map((tx) => ({
      name: view.effectiveTransmissions.length > 1 ? `${view.profile.name} ${tx.id}` : view.profile.name,
      frequencyHz: tx.frequencyHz,
    })),
  };
}

/**
 * The downlinks of every loaded profile that describes a real satellite, one marker per transmission at its effective
 * frequency (task 271): what the operator can choose to measure when no reception is running.
 */
export function allProfileMarkers(list: SatelliteList | null): NamedMarker[] {
  return (list?.profiles ?? [])
    .filter((view) => !view.profile.synthetic)
    .flatMap((view) =>
      view.effectiveTransmissions.map((tx) => ({
        name: view.effectiveTransmissions.length > 1 ? `${view.profile.name} ${tx.id}` : view.profile.name,
        frequencyHz: tx.frequencyHz,
      })),
    );
}

/** What is needed of a frame to place and read markers. */
export type MarkerGeometry = Pick<SpectrumFrame, 'centerHz' | 'spanHz' | 'fftBins'> & { readonly bins: { readonly length: number } };

/** The bin whose frequency is closest to `hertz`, clamped to the frame. */
export function nearestBin(frame: MarkerGeometry, hertz: number): number {
  const count = frame.bins.length;
  if (count === 0) return -1;
  const first = binFrequencyHz(frame, 0);
  const last = binFrequencyHz(frame, count - 1);
  if (count === 1 || last === first) return 0;
  const index = Math.round(((hertz - first) / (last - first)) * (count - 1));
  return Math.min(count - 1, Math.max(0, index));
}

/** Snaps a frequency to the center of the nearest bin of the frame; without a frame it is kept. */
export function snapFrequency(frame: MarkerGeometry | null, hertz: number): number {
  if (frame === null) return hertz;
  const index = nearestBin(frame, hertz);
  return index < 0 ? hertz : binFrequencyHz(frame, index);
}

/** Moves a marker by a number of bins (negative to the left), staying inside the frame. */
export function moveByBins(frame: MarkerGeometry, hertz: number, bins: number): number {
  const index = nearestBin(frame, hertz);
  if (index < 0) return hertz;
  const target = Math.min(frame.bins.length - 1, Math.max(0, index + bins));
  return binFrequencyHz(frame, target);
}

/** Level, dBFS, of the frame at a frequency; `null` when the frequency is outside its span. */
export function levelAt(frame: SpectrumFrame, hertz: number): number | null {
  const half = frame.spanHz / 2;
  if (hertz < frame.centerHz - half || hertz > frame.centerHz + half) return null;
  const index = nearestBin(frame, hertz);
  return index < 0 ? null : binLevelDb(frame, frame.bins[index] ?? 0);
}

export interface MarkerDelta {
  readonly frequencyHz: number;
  /** Level of `b` minus level of `a`; `null` when either is unknown. */
  readonly levelDb: number | null;
}

/** Difference from marker `a` to marker `b`. */
export function markerDelta(
  a: { readonly frequencyHz: number; readonly levelDb: number | null },
  b: { readonly frequencyHz: number; readonly levelDb: number | null },
): MarkerDelta {
  return {
    frequencyHz: b.frequencyHz - a.frequencyHz,
    levelDb: a.levelDb === null || b.levelDb === null ? null : b.levelDb - a.levelDb,
  };
}

/** Where a click goes: adds marker A, then B; with both placed, the nearer one moves. */
export function placeMarker(markers: readonly Marker[], hertz: number): Marker[] {
  const free = MARKER_IDS.find((id) => !markers.some((marker) => marker.id === id));
  if (free !== undefined) return [...markers, { id: free, frequencyHz: hertz }].sort((x, y) => x.id.localeCompare(y.id));
  let nearest = markers[0];
  for (const marker of markers) {
    if (nearest === undefined || Math.abs(marker.frequencyHz - hertz) < Math.abs(nearest.frequencyHz - hertz)) nearest = marker;
  }
  return markers.map((marker) => (marker === nearest ? { ...marker, frequencyHz: hertz } : marker));
}

export function moveMarker(markers: readonly Marker[], id: MarkerId, hertz: number): Marker[] {
  return markers.map((marker) => (marker.id === id ? { ...marker, frequencyHz: hertz } : marker));
}

export function removeMarker(markers: readonly Marker[], id: MarkerId): Marker[] {
  return markers.filter((marker) => marker.id !== id);
}

export interface PeakSearch {
  readonly minSeparationBins: number;
  readonly thresholdDb: number;
}

/**
 * The peak a marker goes to. `direction` 0 is the strongest peak; 1 / -1 is the next peak to the
 * right / left of `fromHz`, by frequency. `null` when no peak stands out.
 */
export function peakForMarker(
  levels: ArrayLike<number>,
  geometry: Pick<SpectrumFrame, 'centerHz' | 'spanHz' | 'fftBins'>,
  fromHz: number,
  direction: -1 | 0 | 1,
  search: PeakSearch,
): Peak | null {
  const peaks = findPeaks(levels, geometry, { count: levels.length, ...search });
  if (direction === 0) return peaks[0] ?? null;
  // A marker already standing on a peak is within half a bin of it: that peak is not "next".
  const bin = geometry.spanHz / Math.max(1, levels.length);
  const beyond = peaks.filter((peak) =>
    direction === 1 ? peak.frequencyHz > fromHz + bin / 2 : peak.frequencyHz < fromHz - bin / 2,
  );
  let best: Peak | null = null;
  for (const peak of beyond) {
    if (best === null || Math.abs(peak.frequencyHz - fromHz) < Math.abs(best.frequencyHz - fromHz)) best = peak;
  }
  return best;
}

/** Reads stored markers back; anything malformed yields no markers. */
export function parseStoredMarkers(text: string | null): Marker[] {
  if (text === null) return [];
  try {
    const value: unknown = JSON.parse(text);
    if (!Array.isArray(value)) return [];
    const markers: Marker[] = [];
    for (const entry of value as unknown[]) {
      if (typeof entry !== 'object' || entry === null) continue;
      const { id, frequencyHz } = entry as { id?: unknown; frequencyHz?: unknown };
      if ((id === 'A' || id === 'B') && typeof frequencyHz === 'number' && Number.isFinite(frequencyHz) && !markers.some((m) => m.id === id)) {
        markers.push({ id, frequencyHz });
      }
    }
    return markers;
  } catch {
    return [];
  }
}
