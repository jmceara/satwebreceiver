// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import capabilitiesSample from '../../../../tests/data/api/sdr-capabilities.json';
import type { SdrAppliedSettings, SdrCapabilities, SdrCapabilitiesAnswer } from '../../api/types';
import { changesOf, draftOf } from './controlDraft';

const CAPABILITIES = (capabilitiesSample as unknown as SdrCapabilitiesAnswer).capabilities as SdrCapabilities;

const APPLIED: SdrAppliedSettings = {
  frequencyHz: 137_500_000,
  sampleRateSps: 2_400_000,
  bandwidthHz: 200_000,
  gain: { overallDb: 20 },
  agc: { mode: null },
};

describe('the draft of the controls', () => {
  it('starts from the applied settings', () => {
    const draft = draftOf(APPLIED, CAPABILITIES);
    expect(draft).toMatchObject({ frequencyHz: 137_500_000, sampleRateSps: 2_400_000, bandwidthHz: 200_000, agc: null });
    expect(draft.gain).toEqual({ mode: 'overall', db: 20 });
  });

  it('offers a starting point only for a receiver that was never configured', () => {
    const draft = draftOf(null, CAPABILITIES);
    expect(draft.frequencyHz).toBe(137_500_000);
    expect(draft.sampleRateSps).toBe(2_400_000);
    expect(draft.gain).toEqual({ mode: 'overall', db: 20 });
  });

  it('sends nothing when nothing changed, and only the fields that did', () => {
    const draft = draftOf(APPLIED, CAPABILITIES);
    expect(changesOf(draft, APPLIED, CAPABILITIES)).toEqual({});
    expect(changesOf({ ...draft, frequencyHz: 137_912_500 }, APPLIED, CAPABILITIES)).toEqual({ frequencyHz: 137_912_500 });
    expect(changesOf({ ...draft, agc: 'auto' }, APPLIED, CAPABILITIES)).toEqual({ agc: { mode: 'auto' } });
    expect(changesOf({ ...draft, gain: { mode: 'overall', db: 25 } }, APPLIED, CAPABILITIES)).toEqual({
      gain: { overallDb: 25 },
    });
  });

  it('needs the frequency, the sample rate and the gain together for a receiver never configured', () => {
    const draft = draftOf(null, CAPABILITIES);
    expect(changesOf(draft, null, CAPABILITIES)).toEqual({
      frequencyHz: 137_500_000,
      sampleRateSps: 2_400_000,
      gain: { overallDb: 20 },
    });
    expect(changesOf({ ...draft, frequencyHz: null }, null, CAPABILITIES)).toBeNull();
    expect(changesOf({ ...draft, gain: null }, null, CAPABILITIES)).toBeNull();
  });

  it('never sends a bandwidth or an AGC the receiver does not have', () => {
    const bare: SdrCapabilities = { ...CAPABILITIES, bandwidths: null, agcModes: [] };
    const draft = { ...draftOf(APPLIED, bare), bandwidthHz: 500_000, agc: 'auto' };
    expect(changesOf(draft, APPLIED, bare)).toEqual({});
  });
});
