// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { signalOf } from '../../test/alignmentFixtures';
import {
  HISTORY_LIMIT,
  TONE_MAX_HZ,
  TONE_MIN_HZ,
  bestOf,
  pushSample,
  sampleOf,
  synchronized,
  toneFor,
  trendOf,
} from './signal';

describe('the trend of the signal', () => {
  it('says rising, falling or steady from the recent values against the ones before', () => {
    expect(trendOf([5, 5, 5, 8, 8, 9])).toBe('rising');
    expect(trendOf([9, 9, 8, 5, 5, 4])).toBe('falling');
    expect(trendOf([8, 8.2, 7.9, 8.1, 8, 8.2])).toBe('steady');
  });

  it('does not say anything with too few values, and skips a gap instead of reading it as zero', () => {
    expect(trendOf([])).toBe('unknown');
    expect(trendOf([5, 6, 7])).toBe('unknown');
    expect(trendOf([null, null, null, 5, null, 5])).toBe('unknown');
    // A gap between two equal readings is not a fall to zero.
    expect(trendOf([8, 8, null, null, 8, 8, 8, 8])).toBe('steady');
  });

  it('needs a change beyond the threshold, so the noise of an estimate does not flip it', () => {
    expect(trendOf([10, 10, 10, 10.4, 10.4, 10.4])).toBe('steady');
    expect(trendOf([10, 10, 10, 10.7, 10.7, 10.7])).toBe('rising');
  });
});

describe('the best value, the history and the tone', () => {
  it('keeps the highest value seen and none when there was none', () => {
    expect(bestOf([3, null, 11.5, 9])).toBe(11.5);
    expect(bestOf([null, null])).toBeNull();
    expect(bestOf([])).toBeNull();
  });

  it('keeps the latest samples up to the limit', () => {
    let history = [] as ReturnType<typeof pushSample>;
    for (let i = 0; i < HISTORY_LIMIT + 5; i += 1) {
      history = pushSample(history, { time: i, snrDb: i, channelPowerDbfs: null, errorRatePercent: null });
    }
    expect(history).toHaveLength(HISTORY_LIMIT);
    expect(history[0]?.time).toBe(5);
    expect(history.at(-1)?.time).toBe(HISTORY_LIMIT + 4);
  });

  it('maps the SNR to a pitch between the limits, higher for a stronger signal, and to silence without a value', () => {
    expect(toneFor(null)).toBeNull();
    expect(toneFor(Number.NaN)).toBeNull();
    expect(toneFor(-20)).toBe(TONE_MIN_HZ);
    expect(toneFor(60)).toBe(TONE_MAX_HZ);
    expect(toneFor(20) ?? 0).toBeGreaterThan(toneFor(5) ?? 0);
  });

  it('takes a sample only from a source that measured', () => {
    expect(sampleOf(signalOf(1, 12), 100)).toEqual({ time: 100, snrDb: 12, channelPowerDbfs: -40, errorRatePercent: 2 });
    const waiting = sampleOf(signalOf(null, null), 200);
    expect(waiting.snrDb).toBeNull();
    expect(waiting.channelPowerDbfs).toBeNull();
    expect(waiting.errorRatePercent).toBeNull();
  });
});

describe('the decoder synchronization', () => {
  it('is synchronized when the counter grew since the previous reading', () => {
    expect(synchronized(signalOf(10), signalOf(25))).toBe(true);
    expect(synchronized(signalOf(10), signalOf(10))).toBe(false);
  });

  it('says nothing without two readings, or from a decoder that does not publish the counter', () => {
    expect(synchronized(null, signalOf(10))).toBeNull();
    expect(synchronized(signalOf(null), signalOf(10))).toBeNull();
    expect(synchronized(signalOf(10), signalOf(null))).toBeNull();
  });
});
