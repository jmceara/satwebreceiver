// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { PipelineList, PipelineSummary, SatelliteList } from '../../api/types';
import { allProfileMarkers } from '../spectrum/markers';
import { runningBandOf } from './runningBand';

const SATELLITES = {
  revision: 'r',
  profiles: [
    {
      profile: { id: 'goes-19', name: 'GOES-19', synthetic: false },
      effectiveTransmissions: [{ id: 'hrit', frequencyHz: 1_694_100_000, profileFrequencyHz: 1_694_000_000, overridden: true }],
    },
    {
      profile: { id: 'demo', name: 'Demo satellite', synthetic: true },
      effectiveTransmissions: [{ id: 'x', frequencyHz: 100_000_000, profileFrequencyHz: 100_000_000, overridden: false }],
    },
  ],
  skipped: [],
  ignoredOverrides: [],
  selections: [],
  suggestion: null,
} as unknown as SatelliteList;

function instance(extra: Partial<PipelineSummary> = {}): PipelineSummary {
  return {
    name: 'goes19-hrit',
    plugin: 'goes-hrit',
    pipeline: 'hrit',
    source: 'rtl:1',
    satellite: 'goes-19',
    autostart: false,
    state: { name: 'Running', reason: null, since: '2026-11-21T12:00:00.000Z' },
    lastError: null,
    ...extra,
  };
}

const listOf = (...instances: PipelineSummary[]): PipelineList => ({ instances });

describe('the band of the running reception (task 271)', () => {
  it('is the downlink in effect of the satellite of the instance that reads from the receiver', () => {
    expect(runningBandOf(listOf(instance()), SATELLITES, 'rtl:1')).toEqual({
      reception: 'goes19-hrit',
      satellite: 'GOES-19',
      centerHz: 1_694_100_000,
      bandwidthHz: 100_000,
    });
  });

  it('is nothing when no instance runs on the receiver, has a satellite, or has a loaded profile', () => {
    const state = (name: 'Stopped' | 'Error') => ({ name, reason: null, since: '2026-11-21T12:00:00.000Z' }) as PipelineSummary['state'];
    expect(runningBandOf(listOf(instance({ state: state('Stopped') })), SATELLITES, 'rtl:1')).toBeNull();
    expect(runningBandOf(listOf(instance()), SATELLITES, 'rtl:2')).toBeNull();
    expect(runningBandOf(listOf(instance({ satellite: null })), SATELLITES, 'rtl:1')).toBeNull();
    expect(runningBandOf(listOf(instance({ satellite: 'unknown-1' })), SATELLITES, 'rtl:1')).toBeNull();
    expect(runningBandOf(null, SATELLITES, 'rtl:1')).toBeNull();
    expect(runningBandOf(listOf(instance()), null, 'rtl:1')).toBeNull();
  });
});

describe('the downlinks to choose from', () => {
  it('lists those of every real profile, never an invented one', () => {
    expect(allProfileMarkers(SATELLITES)).toEqual([{ name: 'GOES-19', frequencyHz: 1_694_100_000 }]);
    expect(allProfileMarkers(null)).toEqual([]);
  });
});
