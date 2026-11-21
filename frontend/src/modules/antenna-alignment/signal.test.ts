// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { AlignmentSignal } from '../../api/types';

import { signalOf } from '../../test/alignmentFixtures';
import {
  HISTORY_LIMIT,
  TONE_MAX_HZ,
  TONE_MIN_HZ,
  NO_LOCK,
  bestOf,
  lockAfter,
  pushSample,
  sampleOf,
  synchronized,
  toneFor,
  trendOf,
} from './signal';

describe('the trend of the signal', () => {
  const of = (before: number, after: number) => [...Array<number>(8).fill(before), ...Array<number>(8).fill(after)];

  it('says rising, falling or steady from the recent values against the ones before', () => {
    expect(trendOf(of(5, 8))).toBe('rising');
    expect(trendOf(of(9, 5))).toBe('falling');
    expect(trendOf([8, 8.2, 7.9, 8.1, 8, 8.2, 8.1, 7.9, 8, 8.3, 7.8, 8.1, 8, 8.2, 7.9, 8])).toBe('steady');
  });

  it('does not say anything with too few values, and skips a gap instead of reading it as zero', () => {
    expect(trendOf([])).toBe('unknown');
    expect(trendOf([5, 6, 7, 8, 9, 10, 11])).toBe('unknown');
    expect(trendOf([null, null, null, 5, null, 5, 6, 7])).toBe('unknown');
    // A gap between two equal readings is not a fall to zero.
    expect(trendOf([8, 8, 8, 8, null, null, 8, 8, 8, 8])).toBe('steady');
  });

  it('needs a change beyond the threshold, so the noise of an estimate does not flip it', () => {
    expect(trendOf(of(10, 10.8))).toBe('steady');
    expect(trendOf(of(10, 11.2))).toBe('rising');
  });

  it('is not flipped by one noisy reading among steady ones', () => {
    // Two seconds of readings at four a second, one of them 4 dB off.
    expect(trendOf([10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 10, 14, 10, 10, 10, 10])).toBe('steady');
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

/** A reading carrying the monitor sample `sample` of the frame counter (task 264). */
function sampled(counter: number, sample: number): AlignmentSignal {
  const signal = signalOf(counter);
  const at = `2026-11-19T12:00:0${String(sample)}.000Z`;
  return { ...signal, decoder: { ...signal.decoder, framesSynchronized: { ...signal.decoder.framesSynchronized, sampledAt: at } } };
}

function follow(readings: readonly AlignmentSignal[]): (boolean | null)[] {
  let lock = NO_LOCK;
  return readings.map((reading) => (lock = lockAfter(lock, reading)).synchronized);
}

describe('the decoder lock followed over readings (task 264)', () => {
  it('keeps the verdict over readings that repeat a monitor sample, as when the page polls faster than the monitor samples', () => {
    // The owner's report: four readings per monitor sample, the counter growing from sample to sample.
    // Before the fix three readings in four said "no lock", and the field score jumped between 85 % and 34 %.
    const readings = [0, 1, 2, 3].flatMap((sample) => [0, 1, 2, 3].map(() => sampled(10 + 100 * sample, sample)));
    expect(follow(readings)).toEqual([null, null, null, null, ...Array<boolean>(12).fill(true)]);
  });

  it('still says "no lock" when the counter does not grow across two different samples', () => {
    expect(follow([sampled(10, 0), sampled(10, 0), sampled(110, 1), sampled(110, 1), sampled(110, 2), sampled(110, 2)])).toEqual([
      null,
      null,
      true,
      true,
      false,
      false,
    ]);
  });

  it('judges every reading as before when the decoder does not say when it sampled the counter', () => {
    expect(follow([signalOf(10), signalOf(10), signalOf(25)])).toEqual([null, false, true]);
    expect(follow([signalOf(null), signalOf(10)])).toEqual([null, null]);
  });
});
