// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { AlignmentSignal, PipelineSummary } from '../api/types';
import { SYMBOLS_PER_FRAME } from '../modules/antenna-alignment/fieldQuality';
import { RTL_DEVICE, RTL_ID } from '../test/simpleSetupFixtures';
import { liveReceptions, mainReception, signalOf } from './reception';

const NOW = '2026-12-24T12:00:00.000Z';

const reception = (name: string, state: string, extra: Partial<PipelineSummary> = {}): PipelineSummary =>
  ({
    name,
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: RTL_ID,
    satellite: 'goes-19',
    autostart: false,
    state: { name: state, reason: null, since: NOW },
    lastError: null,
    restartNeeded: false,
    ...extra,
  }) as PipelineSummary;

/** The answer of the station with a decoder at `corrections` Viterbi corrections per frame. */
const decoder = (corrections: number | null): AlignmentSignal => {
  const metric = (value: number | null) => ({ value, provenance: value === null ? null : ('measured' as const), sampledAt: NOW });
  return {
    time: NOW,
    minIntervalMs: 250,
    degradation: 'normal',
    spectrum: { state: 'noDevice', provenance: 'calculated', device: null, measuredAt: null, snrDb: null, channelPowerDbfs: null, level: null },
    decoder: {
      state: corrections === null ? 'unavailable' : 'available',
      channelErrorRatePercent: metric(corrections === null ? null : (corrections / SYMBOLS_PER_FRAME) * 100),
      signalLevelDbfs: metric(null),
      framesSynchronized: metric(null),
      syncLosses: metric(null),
    },
  } as unknown as AlignmentSignal;
};

describe('the reception of the Simple mode', () => {
  it('is the one that runs, else the one that starts by itself, and never a recording', () => {
    const file = reception('file', 'Running', { source: 'file:test.wav' });
    const stopped = reception('stopped', 'Stopped');
    const own = reception('own', 'Stopped', { autostart: true });
    const running = reception('running', 'Running');
    expect(liveReceptions([file, stopped]).map(({ name }) => name)).toEqual(['stopped']);
    expect(mainReception([file, stopped, own, running])?.name).toBe('running');
    expect(mainReception([file, stopped, own])?.name).toBe('own');
    expect(mainReception([file])).toBeNull();
  });

  it('has a good signal below 500 Viterbi corrections and a weak one from there', () => {
    const running = { reception: reception('a', 'Running'), device: RTL_DEVICE, synchronized: null };
    expect(signalOf({ ...running, signal: decoder(499) })).toBe('good');
    expect(signalOf({ ...running, signal: decoder(500) })).toBe('weak');
    expect(signalOf({ ...running, signal: decoder(null) })).toBe('none');
    expect(signalOf({ ...running, signal: decoder(100), synchronized: false })).toBe('none');
    expect(signalOf({ ...running, signal: null })).toBe('checking');
  });

  it('has no signal when it is stopped or missing, and says when the receiver is unplugged', () => {
    const signal = decoder(100);
    expect(signalOf({ reception: null, device: null, signal, synchronized: null })).toBe('none');
    expect(signalOf({ reception: reception('a', 'Stopped'), device: RTL_DEVICE, signal, synchronized: null })).toBe('none');
    expect(signalOf({ reception: reception('a', 'Running'), device: null, signal, synchronized: null })).toBe('unplugged');
    expect(signalOf({ reception: reception('a', 'Running'), device: { ...RTL_DEVICE, detected: false }, signal, synchronized: null })).toBe('unplugged');
  });
});
