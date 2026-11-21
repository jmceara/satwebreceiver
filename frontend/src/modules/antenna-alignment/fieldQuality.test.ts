// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { signalOf } from '../../test/alignmentFixtures';
import {
  DEFAULT_THRESHOLDS,
  loadThresholds,
  qualityOf,
  saveThresholds,
  thresholdsValid,
  viterbiPerFrame,
  wordOf,
} from './fieldQuality';
import { trendOf } from './signal';

function withErrorRate(rate: number | null, snr: number | null = 12) {
  const signal = signalOf(rate === null ? null : 10, snr);
  return { ...signal, decoder: { ...signal.decoder, channelErrorRatePercent: { value: rate, provenance: 'estimate', sampledAt: null } } };
}

describe('the quality score', () => {
  it('expresses the decoder error rate as Goestools counts Viterbi corrections per frame', () => {
    // goesrecv's own channel error rate of the nominal recording, 2.7 %, is about 436 corrections per frame.
    expect(viterbiPerFrame(2.7)).toBe(442);
    expect(viterbiPerFrame(0)).toBe(0);
    expect(viterbiPerFrame(null)).toBeNull();
  });

  it('uses the decoder when it runs, and says so', () => {
    expect(qualityOf(withErrorRate(0.5), true)).toEqual({ percent: 100, source: 'decoder' }); // 82 per frame
    expect(qualityOf(withErrorRate(3.05), true)).toEqual({ percent: 79, source: 'decoder' }); // 500 per frame
    expect(qualityOf(withErrorRate(12.3), true)).toEqual({ percent: 0, source: 'decoder' }); // 2015 per frame
  });

  it('holds a decoder that lost synchronization below fair', () => {
    expect(qualityOf(withErrorRate(0.5), false)?.percent).toBe(DEFAULT_THRESHOLDS.fair - 1);
    expect(qualityOf(withErrorRate(0.5), null)?.percent).toBe(100);
  });

  it('falls back to the spectrum SNR, and has no score without either source', () => {
    expect(qualityOf(signalOf(null, 7.5), null)).toEqual({ percent: 50, source: 'spectrum' });
    expect(qualityOf(signalOf(null, 20), null)).toEqual({ percent: 100, source: 'spectrum' });
    expect(qualityOf(signalOf(null, -3), null)).toEqual({ percent: 0, source: 'spectrum' });
    expect(qualityOf(signalOf(null, null), null)).toBeNull();
    expect(qualityOf(null, null)).toBeNull();
  });

  it('gives a word for each band of the thresholds', () => {
    expect([0, 34, 35, 64, 65, 89, 90, 100].map((p) => wordOf(p))).toEqual(['weak', 'weak', 'fair', 'fair', 'good', 'good', 'excellent', 'excellent']);
    expect(wordOf(50, { fair: 20, good: 40, excellent: 60 })).toBe('good');
  });

  it('keeps valid thresholds in the browser and refuses the others', () => {
    const store = new Map<string, string>();
    const storage = { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => void store.set(k, v) };
    expect(loadThresholds(storage)).toEqual(DEFAULT_THRESHOLDS);
    expect(thresholdsValid({ fair: 50, good: 40, excellent: 90 })).toBe(false);
    expect(thresholdsValid({ fair: 0, good: 40, excellent: 90 })).toBe(false);
    expect(saveThresholds({ fair: 50, good: 40, excellent: 90 }, storage)).toBe(false);
    expect(saveThresholds({ fair: 30, good: 60, excellent: 85 }, storage)).toBe(true);
    expect(loadThresholds(storage)).toEqual({ fair: 30, good: 60, excellent: 85 });
    store.set('swr.alignment.fieldThresholds', '{"fair":"x"}');
    expect(loadThresholds(storage)).toEqual(DEFAULT_THRESHOLDS);
    store.set('swr.alignment.fieldThresholds', 'not json');
    expect(loadThresholds(storage)).toEqual(DEFAULT_THRESHOLDS);
    const refusing = { getItem: () => { throw new Error('denied'); }, setItem: () => { throw new Error('denied'); } };
    expect(loadThresholds(refusing)).toEqual(DEFAULT_THRESHOLDS);
    expect(saveThresholds({ fair: 30, good: 60, excellent: 85 }, refusing)).toBe(false);
  });

  it('has a trend over recorded scores with a threshold in points', () => {
    expect(trendOf([40, 41, 40, 40, 41, 40, 41, 40, 50, 52, 55, 55, 56, 55, 54, 55], 4)).toBe('rising');
    expect(trendOf([60, 60, 61, 60, 61, 60, 62, 60, 61, 60, 61, 60, 59, 60, 61, 60], 4)).toBe('steady');
    expect(trendOf([80, 79, 81, 80, 80, 79, 81, 80, 60, null, 55, 50, 52, 51, 50, 50, 51], 4)).toBe('falling');
    expect(trendOf([50, null, 60], 4)).toBe('unknown');
  });
});
