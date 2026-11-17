// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { FramePreloader, MAX_CONCURRENT_FRAMES, NOT_READY_RETRY_MS } from './framePreloader';

interface Deferred {
  readonly url: string;
  readonly signal: AbortSignal;
  readonly resolve: (status: number) => void;
  readonly reject: () => void;
}

function bitmap() {
  return { width: 100, height: 50, close: vi.fn() };
}

function response(status: number): Response {
  return { status, ok: status >= 200 && status < 300, blob: () => Promise.resolve(new Blob(['x'])) } as unknown as Response;
}

/** A preloader whose requests wait until the test answers them; `bitmaps` are the ones it made. */
function harness(options: { maxFrames?: number; retryDelayMs?: number } = {}) {
  const pending: Deferred[] = [];
  const bitmaps: ReturnType<typeof bitmap>[] = [];
  let inFlight = 0;
  let mostInFlight = 0;
  const fetcher = vi.fn(
    (url: string, init: { readonly signal: AbortSignal }) =>
      new Promise<Response>((resolve, reject) => {
        inFlight += 1;
        mostInFlight = Math.max(mostInFlight, inFlight);
        const entry: Deferred = {
          url,
          signal: init.signal,
          resolve: (status) => {
            inFlight -= 1;
            pending.splice(pending.indexOf(entry), 1);
            resolve(response(status));
          },
          reject: () => {
            inFlight -= 1;
            pending.splice(pending.indexOf(entry), 1);
            reject(new Error('network'));
          },
        };
        pending.push(entry);
      }),
  );
  const decode = vi.fn(() => {
    const made = bitmap();
    bitmaps.push(made);
    return Promise.resolve(made as unknown as ImageBitmap);
  });
  const preloader = new FramePreloader({
    maxFrames: options.maxFrames ?? 300,
    urlOf: (id) => `/p/${id}`,
    fetcher,
    decode,
    ...(options.retryDelayMs === undefined ? {} : { retryDelayMs: options.retryDelayMs }),
  });
  return { preloader, pending, bitmaps, fetcher, mostInFlight: () => mostInFlight };
}

const settle = async () => {
  for (let i = 0; i < 10; i += 1) await Promise.resolve();
};

/** Answers every request that waits, and the ones that start because of it, with `status`. */
async function answerAll(pending: Deferred[], status = 200): Promise<void> {
  while (pending.length > 0) {
    pending[0]?.resolve(status);
    await settle();
  }
}

const ids = (count: number) => Array.from({ length: count }, (_, n) => `f${String(n)}`);

beforeEach(() => {
  vi.useFakeTimers();
});
afterEach(() => {
  vi.useRealTimers();
});

describe('the frame preloader', () => {
  it('never has more than four requests at the same time and asks for the newest frame first', async () => {
    const h = harness();
    h.preloader.load(ids(10));
    expect(MAX_CONCURRENT_FRAMES).toBe(4);
    expect(h.fetcher.mock.calls.map(([url]) => url)).toEqual(['/p/f9', '/p/f8', '/p/f7', '/p/f6']);
    // Answering one lets the next in line start, never more than four together.
    for (let round = 0; round < 6; round += 1) {
      h.pending[0]?.resolve(200);
      await settle();
    }
    expect(h.fetcher.mock.calls.map(([url]) => url)).toEqual(ids(10).reverse().map((id) => `/p/${id}`));
    await answerAll(h.pending);
    expect(h.mostInFlight()).toBe(4);
    expect(h.preloader.progress()).toEqual({ loaded: 10, missing: 0, total: 10 });
    expect(h.preloader.bitmap('f0')).not.toBeNull();
  });

  it('reports each frame as it arrives and notifies the listeners', async () => {
    const h = harness();
    const listener = vi.fn();
    h.preloader.subscribe(listener);
    h.preloader.load(['a', 'b']);
    const before = h.preloader.getVersion();
    expect(h.preloader.state('b')).toBe('loading');
    h.pending[0]?.resolve(200);
    await settle();
    expect(h.preloader.state('b')).toBe('ready');
    expect(h.preloader.progress()).toEqual({ loaded: 1, missing: 0, total: 2 });
    expect(h.preloader.getVersion()).toBeGreaterThan(before);
    expect(listener).toHaveBeenCalled();
  });

  it('closes every bitmap when the series changes, when it is disposed and when an answer arrives late', async () => {
    const h = harness();
    h.preloader.load(['a', 'b', 'c']);
    await answerAll(h.pending);
    expect(h.bitmaps).toHaveLength(3);
    expect(h.bitmaps.every((made) => made.close.mock.calls.length === 0)).toBe(true);
    // A new series: the old bitmaps are closed and the old requests cancelled.
    h.preloader.load(['x', 'y']);
    expect(h.bitmaps.every((made) => made.close.mock.calls.length === 1)).toBe(true);
    expect(h.preloader.bitmap('a')).toBeNull();
    const waiting = [...h.pending];
    h.preloader.dispose();
    expect(waiting.every((request) => request.signal.aborted)).toBe(true);
    // An answer that arrives after the page was left keeps nothing.
    for (const request of waiting) request.resolve(200);
    await settle();
    expect(h.preloader.progress().loaded).toBe(0);
    expect(h.bitmaps.length).toBeGreaterThanOrEqual(3);
    expect(h.bitmaps.every((made) => made.close.mock.calls.length === 1)).toBe(true);
  });

  it('asks once more after ten seconds for a preview that is not ready, then gives it up', async () => {
    const h = harness();
    h.preloader.load(['a']);
    h.pending[0]?.resolve(503);
    await settle();
    expect(h.preloader.state('a')).toBe('pending');
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(NOT_READY_RETRY_MS - 1);
    expect(h.fetcher).toHaveBeenCalledTimes(1);
    vi.advanceTimersByTime(1);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    h.pending[0]?.resolve(503);
    await settle();
    expect(h.preloader.state('a')).toBe('missing');
    vi.advanceTimersByTime(60_000);
    expect(h.fetcher).toHaveBeenCalledTimes(2);
    expect(h.preloader.progress()).toEqual({ loaded: 0, missing: 1, total: 1 });
  });

  it('shows the frame after a retry that succeeds, and a waiting retry does not hold a request slot', async () => {
    const h = harness();
    h.preloader.load(ids(6));
    h.pending[0]?.resolve(503);
    await settle();
    // Four were started; the one waiting for its retry gave its place to the next one.
    expect(h.fetcher).toHaveBeenCalledTimes(5);
    vi.advanceTimersByTime(NOT_READY_RETRY_MS);
    await answerAll(h.pending);
    expect(h.preloader.state('f5')).toBe('ready');
    expect(h.preloader.progress()).toEqual({ loaded: 6, missing: 0, total: 6 });
    expect(h.mostInFlight()).toBeLessThanOrEqual(4);
  });

  it('gives a frame up at once for any other failure', async () => {
    const h = harness();
    h.preloader.load(['a', 'b', 'c']);
    h.pending[0]?.resolve(404);
    h.pending[0]?.reject();
    await settle();
    expect(h.preloader.state('c')).toBe('missing');
    expect(h.preloader.state('b')).toBe('missing');
    vi.advanceTimersByTime(60_000);
    expect(h.fetcher).toHaveBeenCalledTimes(3);
  });

  it('keeps at most the allowed number of bitmaps: the newest frames', async () => {
    const h = harness({ maxFrames: 3 });
    h.preloader.load(ids(5));
    expect(h.preloader.state('f0')).toBe('missing');
    expect(h.preloader.state('f1')).toBe('missing');
    expect(h.fetcher).toHaveBeenCalledTimes(3);
    await answerAll(h.pending);
    expect(h.bitmaps).toHaveLength(3);
    expect(h.preloader.progress()).toEqual({ loaded: 3, missing: 2, total: 5 });
  });
});
