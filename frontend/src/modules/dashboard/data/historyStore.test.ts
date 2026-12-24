// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { HistoryAnswer, HistoryQuery, SeriesHistory } from '../../../api/metricsHistory';
import { BATCH_DELAY_MS, HistoryStore } from './historyStore';

const series = (name: string): SeriesHistory => ({
  name,
  unit: 'x',
  kind: 'gauge',
  points: [[0, 1, 1, 1, 1]],
  latest: null,
  summary: { min: 1, mean: 1, max: 1, change: 0 },
  previous: null,
});
const answer = (names: readonly string[]): HistoryAnswer => ({ from: '2026-12-24T10:00:00Z', to: '2026-12-24T16:00:00Z', stepSeconds: 60, tier: 'minute', series: names.map(series) });

const KEY = { range: '6h', points: 360 } as const;

describe('HistoryStore', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('gathers what the widgets of one render ask for into one request per range', async () => {
    const queries: HistoryQuery[] = [];
    const store = new HistoryStore((query) => {
      queries.push(query);
      return Promise.resolve(answer(query.names));
    });
    store.want(KEY, ['a', 'b']);
    store.want(KEY, ['b', 'c']);
    store.want({ range: '1h', points: 360 }, ['a']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(queries).toHaveLength(2);
    expect(queries.find((query) => query.range === '6h')?.names).toEqual(['a', 'b', 'c']);
    expect(store.stateOf(KEY).series.size).toBe(3);
    expect(store.stateOf(KEY).status).toBe('ready');
  });

  it('asks for the previous period except for 7 days', async () => {
    const queries: HistoryQuery[] = [];
    const store = new HistoryStore((query) => {
      queries.push(query);
      return Promise.resolve(answer(query.names));
    });
    store.want(KEY, ['a']);
    store.want({ range: '7d', points: 360 }, ['a']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(queries.map((query) => [query.range, query.compare])).toEqual([['6h', true], ['7d', false]]);
  });

  it('splits more than 24 names into requests of 24', async () => {
    const sizes: number[] = [];
    const store = new HistoryStore((query) => {
      sizes.push(query.names.length);
      return Promise.resolve(answer(query.names));
    });
    store.want(KEY, Array.from({ length: 50 }, (_, index) => `s${String(index)}`));
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(sizes.sort((a, b) => a - b)).toEqual([2, 24, 24]);
  });

  it('does not ask again for what it has, and asks only for the new name', async () => {
    const queries: HistoryQuery[] = [];
    const store = new HistoryStore((query) => {
      queries.push(query);
      return Promise.resolve(answer(query.names));
    });
    store.want(KEY, ['a']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    store.want(KEY, ['a', 'b']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(queries.map((query) => query.names)).toEqual([['a'], ['b']]);
  });

  it('reads everything again on refresh', async () => {
    const queries: HistoryQuery[] = [];
    const store = new HistoryStore((query) => {
      queries.push(query);
      return Promise.resolve(answer(query.names));
    });
    store.want(KEY, ['a', 'b']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    store.refresh();
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(queries).toHaveLength(2);
    expect(queries[1]?.names).toEqual(['a', 'b']);
    expect(store.stateOf(KEY).version).toBe(2);
  });

  it('reports a failure, and keeps what it had when a refresh fails', async () => {
    let fail = false;
    const store = new HistoryStore((query) => (fail ? Promise.reject(new Error('down')) : Promise.resolve(answer(query.names))));
    store.want(KEY, ['a']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    fail = true;
    store.refresh();
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(store.stateOf(KEY).status).toBe('ready');
    expect(store.stateOf(KEY).series.size).toBe(1);
    const other = new HistoryStore(() => Promise.reject(new Error('down')));
    other.want(KEY, ['a']);
    await vi.advanceTimersByTimeAsync(BATCH_DELAY_MS + 1);
    expect(other.stateOf(KEY).status).toBe('error');
  });
});
