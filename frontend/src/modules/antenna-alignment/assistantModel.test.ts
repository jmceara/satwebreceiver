// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { AlignmentEntry, SdrDevice, SdrDeviceStatus } from '../../api/types';
import { signalOf } from '../../test/alignmentFixtures';
import { POINTING, POINTING_ELEMENTS, pointingWith } from '../../test/pointingFixtures';
import {
  STEP_COUNT,
  STEP_IDS,
  SUMMARY_PREFIX,
  bestOf,
  noneBlocked,
  pointingChecks,
  receiverChecks,
  scoreOf,
  sessionEntries,
  stationCheck,
  stepIdOf,
} from './assistantModel';

function entry(id: number, over: Partial<AlignmentEntry> = {}): AlignmentEntry {
  return {
    id,
    recordedAt: `2026-11-20T10:${String(10 + id).padStart(2, '0')}:00Z`,
    device: null,
    satellite: 'goes-19',
    azimuthDeg: 231.5,
    elevationDeg: 41,
    skewDeg: null,
    notes: '',
    spectrum: null,
    decoder: null,
    ...over,
  };
}

const spectrum = (snrDb: number) => ({ provenance: 'calculated', snrDb, channelPowerDbfs: -40, level: 'usable' });
const decoder = (rate: number | null) => ({ provenance: 'estimate', channelErrorRatePercent: rate, signalLevelDbfs: null });

function device(lifecycle: string): SdrDevice {
  return {
    id: 'sim',
    driver: 'simulated',
    manufacturer: null,
    model: null,
    serial: null,
    firmware: null,
    simulated: true,
    stableIdentifier: true,
    detected: true,
    configured: true,
    availability: { state: 'free', lifecycle, standardState: 'Running', reason: null, owner: null },
    capabilities: 'live',
  };
}

function status(frequencyHz: number | null, biasTee?: SdrDeviceStatus['biasTee']): SdrDeviceStatus {
  return {
    device: 'sim',
    state: { lifecycle: 'connected', standardState: 'Running', reason: null },
    settings: frequencyHz === null ? null : { frequencyHz, sampleRateSps: 1_000_000, bandwidthHz: null },
    ...(biasTee === undefined ? {} : { biasTee }),
  };
}

describe('the steps', () => {
  it('has the eight steps of the requirements in order', () => {
    expect(STEP_COUNT).toBe(8);
    expect(STEP_IDS).toEqual(['satellite', 'location', 'pointing', 'angles', 'signal', 'record', 'compare', 'best']);
  });

  it('maps a stored number to a step and never leaves the range', () => {
    expect(stepIdOf(1)).toBe('satellite');
    expect(stepIdOf(8)).toBe('best');
    expect(stepIdOf(0)).toBe('satellite');
    expect(stepIdOf(99)).toBe('best');
    expect(stepIdOf(3.9)).toBe('pointing');
  });
});

describe('the quality of a recorded entry', () => {
  it('uses the decoder error rate as Viterbi corrections per frame, like the field mode', () => {
    // 0.61 % of 16 384 symbols is 100 corrections per frame: the best score.
    expect(scoreOf(entry(1, { decoder: decoder(0.61) }))).toEqual({ percent: 100, source: 'decoder' });
    // 3.05 % is 500 per frame, the Goestools goal.
    expect(scoreOf(entry(1, { decoder: decoder(3.05) }))?.source).toBe('decoder');
    expect(scoreOf(entry(1, { decoder: decoder(12.2) }))).toEqual({ percent: 0, source: 'decoder' });
  });

  it('prefers the decoder to the spectrum when both are recorded', () => {
    expect(scoreOf(entry(1, { decoder: decoder(0.61), spectrum: spectrum(3) }))?.source).toBe('decoder');
  });

  it('falls back to the SNR of the spectrum, 0 % at 0 dB and 100 % at 15 dB', () => {
    expect(scoreOf(entry(1, { spectrum: spectrum(7.5) }))).toEqual({ percent: 50, source: 'spectrum' });
    expect(scoreOf(entry(1, { spectrum: spectrum(20) }))).toEqual({ percent: 100, source: 'spectrum' });
    expect(scoreOf(entry(1, { decoder: decoder(null), spectrum: spectrum(15) }))).toEqual({ percent: 100, source: 'spectrum' });
  });

  it('gives no score, never zero, when the entry has no reading', () => {
    expect(scoreOf(entry(1))).toBeNull();
    expect(scoreOf(entry(1, { decoder: decoder(null) }))).toBeNull();
  });
});

describe('the positions of the session', () => {
  const entries = [
    entry(1, { spectrum: spectrum(5) }),
    entry(2, { spectrum: spectrum(12) }),
    entry(3, { satellite: 'other', spectrum: spectrum(15) }),
    entry(4, { notes: `${SUMMARY_PREFIX} Best alignment`, spectrum: spectrum(15) }),
    entry(5),
  ];

  it('keeps the entries of the chosen satellite, not the assistant summaries, newest first, each with its score', () => {
    const listed = sessionEntries(entries, 'goes-19', null);
    expect(listed.map((item) => item.entry.id)).toEqual([5, 2, 1]);
    expect(listed.map((item) => item.percent)).toEqual([null, 80, 33]);
  });

  it('keeps only what was recorded since the session started', () => {
    expect(sessionEntries(entries, 'goes-19', '2026-11-20T10:12:30Z').map((item) => item.entry.id)).toEqual([5]);
  });

  it('keeps every satellite when none is chosen', () => {
    expect(sessionEntries(entries, null, null).map((item) => item.entry.id)).toEqual([5, 3, 2, 1]);
  });

  it('is not confused by a time it cannot read', () => {
    expect(sessionEntries([entry(1, { recordedAt: 'later' })], 'goes-19', '2026-11-20T10:00:00Z')).toHaveLength(1);
  });
});

describe('the best alignment', () => {
  const scored = (list: AlignmentEntry[]) => sessionEntries(list, 'goes-19', null);

  it('is the highest score', () => {
    const best = bestOf(scored([entry(1, { spectrum: spectrum(5) }), entry(2, { spectrum: spectrum(12) }), entry(3, { spectrum: spectrum(9) })]));
    expect(best?.entry.id).toBe(2);
    expect(best?.percent).toBe(80);
  });

  it('takes the most recent of equal scores', () => {
    expect(bestOf(scored([entry(1, { spectrum: spectrum(9) }), entry(2, { spectrum: spectrum(9) })]))?.entry.id).toBe(2);
  });

  it('is never an entry with no reading, and nothing when none has one', () => {
    expect(bestOf(scored([entry(1), entry(2, { spectrum: spectrum(1) })]))?.entry.id).toBe(2);
    expect(bestOf(scored([entry(1), entry(2)]))).toBeNull();
    expect(bestOf([])).toBeNull();
  });

  it('compares the decoder and the spectrum on the same scale', () => {
    const best = bestOf(scored([entry(1, { spectrum: spectrum(14) }), entry(2, { decoder: decoder(3.05) })]));
    // 14 dB is 93 %; 500 corrections per frame is 79 %.
    expect(best?.entry.id).toBe(1);
  });
});

describe('the pre-checks', () => {
  it('blocks without a station and passes with one', () => {
    expect(stationCheck(false)).toMatchObject({ id: 'station', state: 'blocked', variant: 'none' });
    expect(stationCheck(true)).toMatchObject({ state: 'ok', variant: 'registered' });
  });

  it('does not know the visibility before the pointing is calculated, and blocks when the orbital data are missing', () => {
    const unknown = pointingChecks(null, null);
    expect(unknown.map((check) => [check.id, check.state])).toEqual([
      ['visible', 'info'],
      ['orbital', 'info'],
    ]);
    expect(pointingChecks(null, 'pointing.no_orbital_elements')[1]).toMatchObject({ id: 'orbital', state: 'blocked', variant: 'missing' });
    expect(pointingChecks(null, 'pointing.no_position')[1]?.state).toBe('blocked');
    expect(pointingChecks(null, 'pointing.station_not_registered')[1]?.state).toBe('info');
  });

  it('passes a visible satellite and reports the nominal position as a note, not as a problem', () => {
    const [visible, orbital] = pointingChecks(POINTING, null);
    expect(visible).toMatchObject({ state: 'ok', variant: 'visible' });
    expect(orbital).toMatchObject({ state: 'info', variant: 'nominal' });
    expect(noneBlocked(pointingChecks(POINTING, null))).toBe(true);
  });

  it('blocks a satellite below the horizon or the mask and warns when it is low', () => {
    const below = pointingWith({ visibility: { state: 'belowHorizon', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 } });
    expect(pointingChecks(below, null)[0]).toMatchObject({ state: 'blocked', variant: 'belowHorizon' });
    const mask = pointingWith({ visibility: { state: 'belowMask', maskDeg: 5, lowElevationWarning: false, lowElevationThresholdDeg: 10 } });
    expect(pointingChecks(mask, null)[0]).toMatchObject({ state: 'blocked', variant: 'belowMask', params: { mask: 5 } });
    const low = pointingWith({ visibility: { state: 'visible', maskDeg: 5, lowElevationWarning: true, lowElevationThresholdDeg: 10 } });
    expect(pointingChecks(low, null)[0]).toMatchObject({ state: 'warning', variant: 'low', params: { threshold: 10 } });
    expect(noneBlocked(pointingChecks(below, null))).toBe(false);
    expect(noneBlocked(pointingChecks(low, null))).toBe(true);
  });

  it('judges the age of the orbital elements', () => {
    const old = pointingWith({ position: { source: 'orbital', nominalLongitudeDeg: null, elements: POINTING_ELEMENTS } });
    expect(pointingChecks(old, null)[1]).toMatchObject({ state: 'warning', variant: 'old', params: { days: 7 } });
    const fresh = pointingWith({ position: { source: 'orbital', nominalLongitudeDeg: null, elements: { ...POINTING_ELEMENTS, ageState: 'fresh' } } });
    expect(pointingChecks(fresh, null)[1]).toMatchObject({ state: 'ok', variant: 'fresh' });
  });

  it('blocks without a receiver, or one that is not open', () => {
    expect(receiverChecks(null, null, null)).toEqual([{ id: 'receiver', state: 'blocked', variant: 'noDevice' }]);
    expect(receiverChecks(device('disconnected'), null, null)).toEqual([{ id: 'receiver', state: 'blocked', variant: 'notOpen' }]);
  });

  it('calls an open receiver tuned through its frequency, a pipeline or a spectrum band', () => {
    expect(receiverChecks(device('connected'), status(1_694_100_000), null)[0]).toMatchObject({ state: 'ok', variant: 'tuned', params: { mhz: 1694.1 } });
    expect(receiverChecks(device('streaming'), status(null), signalOf(40, null))[0]).toMatchObject({ state: 'ok', variant: 'pipeline' });
    expect(receiverChecks(device('streaming'), status(null), signalOf(null, 12))[0]).toMatchObject({ state: 'ok', variant: 'spectrum' });
    expect(receiverChecks(device('streaming'), status(null), signalOf(null, null))[0]).toMatchObject({ state: 'ok', variant: 'spectrum' });
  });

  it('warns when an open receiver has no frequency, no band and no pipeline', () => {
    const noBand = signalOf(null, null);
    noBand.spectrum.state = 'noBand';
    expect(receiverChecks(device('connected'), status(null), noBand)[0]).toMatchObject({ state: 'warning', variant: 'notTuned' });
    expect(receiverChecks(device('connected'), null, null)[0]).toMatchObject({ state: 'warning', variant: 'notTuned' });
  });

  it('shows the Bias-T as the status reports it, and warns when it is on', () => {
    const bias = (support: 'supported' | 'unsupported' | 'unknown', enabled: boolean | null) =>
      receiverChecks(device('connected'), status(1e9, { support, enabled, provenance: 'read_back', storedChoice: null }), null)[1];
    expect(bias('supported', true)).toMatchObject({ id: 'biasTee', state: 'warning', variant: 'on' });
    expect(bias('supported', false)).toMatchObject({ state: 'info', variant: 'off' });
    expect(bias('unsupported', null)).toMatchObject({ state: 'info', variant: 'unsupported' });
    expect(bias('unknown', null)).toMatchObject({ state: 'info', variant: 'unknown' });
    expect(bias('supported', null)).toMatchObject({ variant: 'unknown' });
    expect(receiverChecks(device('connected'), status(1e9), null)[1]).toMatchObject({ variant: 'unknown' });
  });
});
