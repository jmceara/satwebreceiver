// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { decodeSpectrumFrame } from '../../api/spectrumFrame';
import type { PipelineList, SatelliteList } from '../../api/types';
import { encodeFrame, toneBins } from '../../test/spectrumFixtures';
import {
  levelAt,
  markerDelta,
  moveByBins,
  moveMarker,
  parseStoredMarkers,
  runningReceptionOf,
  peakForMarker,
  placeMarker,
  removeMarker,
  snapFrequency,
} from './markers';

function frame(bins: number[]) {
  const decoded = decodeSpectrumFrame(encodeFrame({ bins, centerHz: 100_000_000, spanHz: 1_000_000 }));
  if (decoded === null) throw new Error('bad frame');
  return decoded;
}

describe('marker placement and snapping', () => {
  const f = frame(toneBins(100, 40, -30));

  it('snaps to the center of the nearest bin and keeps the frequency without a frame', () => {
    const snapped = snapFrequency(f, 100_123_456);
    expect(Math.abs(snapped - 100_123_456)).toBeLessThanOrEqual(5_000);
    expect(snapFrequency(f, snapped)).toBe(snapped);
    expect(snapFrequency(null, 100_123_456)).toBe(100_123_456);
  });

  it('moves by bins and stays inside the frame', () => {
    const start = snapFrequency(f, 100_000_000);
    expect(moveByBins(f, start, 1) - start).toBeCloseTo(10_000, 0);
    expect(moveByBins(f, start, -1000)).toBe(snapFrequency(f, 99_000_000));
  });

  it('adds A then B, then moves the nearer one; removes by id', () => {
    let markers = placeMarker([], 100_000_000);
    markers = placeMarker(markers, 100_400_000);
    expect(markers.map((m) => m.id)).toEqual(['A', 'B']);
    markers = placeMarker(markers, 100_300_000);
    expect(markers).toEqual([
      { id: 'A', frequencyHz: 100_000_000 },
      { id: 'B', frequencyHz: 100_300_000 },
    ]);
    expect(moveMarker(markers, 'A', 5)[0]?.frequencyHz).toBe(5);
    expect(removeMarker(markers, 'A')).toEqual([{ id: 'B', frequencyHz: 100_300_000 }]);
    expect(placeMarker(removeMarker(markers, 'A'), 1)[0]?.id).toBe('A');
  });
});

describe('marker readout', () => {
  const f = frame(toneBins(100, 40, -30));

  it('reads the level at a frequency, or nothing outside the span', () => {
    const tone = snapFrequency(f, 99_900_000);
    expect(levelAt(f, tone)).toBeCloseTo(-30, 0);
    expect(levelAt(f, 98_000_000)).toBeNull();
  });

  it('gives the delta from A to B, with no level delta when one is unknown', () => {
    expect(markerDelta({ frequencyHz: 10, levelDb: -30 }, { frequencyHz: 25, levelDb: -50 })).toEqual({ frequencyHz: 15, levelDb: -20 });
    expect(markerDelta({ frequencyHz: 10, levelDb: null }, { frequencyHz: 5, levelDb: -50 })).toEqual({ frequencyHz: -5, levelDb: null });
  });
});

describe('marker to peak', () => {
  const levels = new Float32Array(100).fill(-90);
  levels[20] = -40;
  levels[50] = -30;
  levels[80] = -50;
  const geometry = { centerHz: 100_000_000, spanHz: 1_000_000, fftBins: 100 };
  const search = { minSeparationBins: 2, thresholdDb: 10 };

  it('finds the strongest peak and the next one to either side', () => {
    expect(peakForMarker(levels, geometry, 0, 0, search)?.index).toBe(50);
    const at50 = peakForMarker(levels, geometry, 0, 0, search)?.frequencyHz ?? 0;
    expect(peakForMarker(levels, geometry, at50, 1, search)?.index).toBe(80);
    expect(peakForMarker(levels, geometry, at50, -1, search)?.index).toBe(20);
    const at80 = peakForMarker(levels, geometry, at50, 1, search)?.frequencyHz ?? 0;
    expect(peakForMarker(levels, geometry, at80, 1, search)).toBeNull();
  });

  it('finds nothing in flat noise', () => {
    expect(peakForMarker(new Float32Array(50).fill(-90), geometry, 0, 0, search)).toBeNull();
  });
});

describe('stored markers', () => {
  it('reads valid entries and ignores everything malformed', () => {
    const text = '[{"id":"A","frequencyHz":1},{"id":"A","frequencyHz":2},{"id":"C","frequencyHz":3},{"id":"B","frequencyHz":"x"}]';
    expect(parseStoredMarkers(text)).toEqual([{ id: 'A', frequencyHz: 1 }]);
    expect(parseStoredMarkers('nope')).toEqual([]);
    expect(parseStoredMarkers(null)).toEqual([]);
  });
});

describe('the reception of a receiver', () => {
  const satellites = {
    revision: 'r',
    profiles: [{ profile: { id: 'goes-19', name: 'GOES-19', synthetic: false }, effectiveTransmissions: [{ id: 'hrit', frequencyHz: 1_694_100_000 }] }],
    skipped: [],
    ignoredOverrides: [],
    selections: [],
    suggestion: null,
  } as unknown as SatelliteList;
  const pipelines = (state: string) =>
    ({ instances: [{ name: 'goes', source: 'dev', satellite: 'goes-19', state: { name: state } }] }) as unknown as PipelineList;

  it('is the instance the device names as its owner, in any state, with the downlink of its satellite', () => {
    expect(runningReceptionOf(pipelines('Warning'), satellites, 'dev', 'goes')).toEqual({
      name: 'goes',
      satellite: 'GOES-19',
      markers: [{ name: 'GOES-19', frequencyHz: 1_694_100_000 }],
    });
  });

  it('is a running instance of the receiver without an owner, and none otherwise', () => {
    expect(runningReceptionOf(pipelines('Running'), satellites, 'dev')?.name).toBe('goes');
    expect(runningReceptionOf(pipelines('Stopped'), satellites, 'dev')).toBeNull();
    expect(runningReceptionOf(pipelines('Running'), null, 'dev')).toEqual({ name: 'goes', satellite: null, markers: [] });
  });
});
