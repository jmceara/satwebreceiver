// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { SocketSubscriber } from '../../api/socket';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import {
  CONSTELLATION_CHANNEL,
  ConstellationPanel,
  type ConstellationData,
  decodeConstellation,
  isConstellationData,
} from './ConstellationPanel';

/** Base64 of interleaved `i8` pairs, as the server sends them. */
function encodePoints(pairs: readonly (readonly [number, number])[]): string {
  return btoa(String.fromCharCode(...pairs.flatMap(([i, q]) => [i & 0xff, q & 0xff])));
}

function message(overrides: Partial<ConstellationData> = {}): ConstellationData {
  const pairs: [number, number][] = [];
  for (let k = 0; k < 200; k += 1) pairs.push([k % 2 === 0 ? 64 : -64, (k % 7) - 3]);
  return {
    instance: 'goes-east',
    time: '2026-11-15T10:00:00.000Z',
    locked: true,
    merDb: 14.26,
    count: pairs.length,
    points: encodePoints(pairs),
    ...overrides,
  };
}

interface Harness {
  readonly subscribe: ReturnType<typeof vi.fn>;
  readonly subscribers: SocketSubscriber<ConstellationData>[];
  readonly stops: ReturnType<typeof vi.fn>[];
}

function harness(): Harness {
  const subscribers: SocketSubscriber<ConstellationData>[] = [];
  const stops: ReturnType<typeof vi.fn>[] = [];
  const subscribe = vi.fn((channel: string, _accept: unknown, subscriber: SocketSubscriber<ConstellationData>) => {
    expect(channel).toBe(CONSTELLATION_CHANNEL);
    subscribers.push(subscriber);
    const stop = vi.fn();
    stops.push(stop);
    return stop;
  });
  return { subscribe, subscribers, stops };
}

function send(h: Harness, data: ConstellationData) {
  const subscriber = h.subscribers.at(-1);
  if (subscriber === undefined) throw new Error('not subscribed');
  act(() => {
    subscriber.onEvent({ channel: CONSTELLATION_CHANNEL, seq: 1, time: '2026-11-15T10:00:00.000Z', dropped: 0, data });
  });
}

/** A 2D context that records what is drawn. */
function mockCanvas() {
  const context = {
    globalAlpha: 1,
    fillStyle: '',
    strokeStyle: '',
    lineWidth: 1,
    fillRect: vi.fn(),
    beginPath: vi.fn(),
    moveTo: vi.fn(),
    lineTo: vi.fn(),
    stroke: vi.fn(),
    arc: vi.fn(),
  };
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(context as unknown as CanvasRenderingContext2D);
  return context;
}

function renderPanel(h: Harness) {
  return render(
    <TestProviders>
      <ConstellationPanel services={{ socket: { subscribe: h.subscribe as never } }} />
    </TestProviders>,
  );
}

afterEach(() => {
  vi.restoreAllMocks();
});

describe('the constellation data', () => {
  it('is checked and decoded to normalized points', () => {
    expect(isConstellationData(message())).toBe(true);
    expect(isConstellationData({ ...message(), merDb: 'x' })).toBe(false);
    expect(isConstellationData(null)).toBe(false);
    const frame = decodeConstellation(message({ count: 2, points: encodePoints([[127, -127], [64, 0]]) }));
    expect(frame?.points).toHaveLength(4);
    expect(frame?.points[0]).toBeCloseTo(2);
    expect(frame?.points[1]).toBeCloseTo(-2);
    expect(frame?.points[2]).toBeCloseTo(1.008, 2);
    expect(decodeConstellation(message({ instance: null, count: 0, points: '' }))).toBeNull();
    expect(decodeConstellation(message({ points: '%%%' }))).toBeNull();
  });
});

describe('the constellation panel', () => {
  it('says that no pipeline runs until a frame arrives, and draws nothing', async () => {
    const context = mockCanvas();
    const h = harness();
    const { container } = renderPanel(h);
    expect(screen.getByText('No pipeline running')).toBeInTheDocument();
    expect(h.subscribe).toHaveBeenCalledOnce();
    expect(context.fillRect).not.toHaveBeenCalled();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('draws the points with persistence, the ideal points, the MER labeled calculated and the lock', async () => {
    const context = mockCanvas();
    const h = harness();
    const { container } = renderPanel(h);
    send(h, message());
    expect(screen.getByRole('img', { name: 'Constellation of goes-east: 200 symbols' })).toBeInTheDocument();
    expect(screen.getByText('MER (calculated)')).toBeInTheDocument();
    expect(screen.getByText('14.3')).toBeInTheDocument();
    expect(screen.getByText('Locked')).toBeInTheDocument();
    // One fade of the whole plot, then one dot per symbol; two ideal points.
    expect(context.fillRect).toHaveBeenCalledTimes(201);
    expect(context.fillRect).toHaveBeenNthCalledWith(1, 0, 0, 320, 320);
    expect(context.arc).toHaveBeenCalledTimes(2);
    expect(await accessibilityViolations(container)).toEqual([]);
    // The next frame is drawn over the previous one (no clear).
    send(h, message({ locked: false, merDb: null }));
    expect(context.fillRect).toHaveBeenCalledTimes(402);
    expect(screen.getByText('Not locked')).toBeInTheDocument();
    expect(screen.getByText('—')).toBeInTheDocument();
    // The pipeline stops.
    send(h, message({ instance: null, count: 0, points: '', locked: null, merDb: null }));
    expect(screen.getByText('No pipeline running')).toBeInTheDocument();
  });

  it('draws the four ideal points of a QPSK reception', () => {
    const context = mockCanvas();
    const h = harness();
    renderPanel(h);
    send(h, message({ modulation: 'qpsk' }));
    expect(context.arc).toHaveBeenCalledTimes(4);
  });

  it('unsubscribes while the tab is hidden and subscribes again when it is shown', () => {
    mockCanvas();
    const h = harness();
    renderPanel(h);
    const state = vi.spyOn(document, 'visibilityState', 'get');
    state.mockReturnValue('hidden');
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(h.stops[0]).toHaveBeenCalledOnce();
    expect(screen.getByText('Paused while the page is hidden.')).toBeInTheDocument();
    state.mockReturnValue('visible');
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(h.subscribe).toHaveBeenCalledTimes(2);
  });
});
