// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { MonitorSnapshot, QualityMeasurements, QualityPoint, QualitySeriesAnswer, QualitySeriesQuery } from '../../api/types';
import type { SocketSubscriber } from '../../api/socket';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { CHARTS, chartData, currentOf, namesOf, ratesOf } from './charts';
import { LIVE_BUFFER_POINTS, maxPointsFor, type QualityServices } from './useQualitySeries';
import { ReceptionQualityPage } from './ReceptionQualityPage';
import { markersOf, valueText } from './settingChanges';

// uPlot draws on a canvas, which jsdom does not have: the constructor records what it is given.
const plots = vi.hoisted(() => [] as { data: unknown; destroyed: boolean }[]);
vi.mock('uplot', () => {
  class Plot {
    data: unknown;
    destroyed = false;
    constructor(_options: unknown, data: unknown) {
      this.data = data;
      plots.push(this);
    }
    setData(data: unknown) {
      this.data = data;
    }
    setSize() {}
    setScale() {}
    destroy() {
      this.destroyed = true;
    }
    static tzDate = (date: Date) => date;
    static rangeNum = (min: number, max: number) => [min, max];
    static paths = { stepped: () => 'stepped' };
  }
  return { default: Plot };
});

// Synthetic data of the shape of GET /api/v1/quality/series (the backend contract test is
// crates/swr-api/tests/quality.rs); no real station data.
const NOW = Date.parse('2026-11-18T12:00:30.000Z');

function stamp(ms: number): string {
  return new Date(ms).toISOString().replace(/\.\d{3}Z$/, 'Z');
}

/** Three minutes ending a minute before now; `last` is the value of the minute. */
function points(lasts: readonly number[]): QualityPoint[] {
  return lasts.map((last, index) => [stamp(NOW - (lasts.length - index) * 60_000), last - 1, last - 0.5, last + 1, last, 12, 0]);
}

const STORED: Record<string, QualityPoint[]> = {
  'pipeline.locked': points([1, 1, 1]),
  'pipeline.mer_db': points([8, 9, 10]),
  'pipeline.carrier_offset_hz': points([10, 11, 13]),
  'pipeline.channel_error_rate_percent': points([1, 2, 3]),
  'pipeline.rs_octets_corrected': points([100, 160, 280]),
  'pipeline.frames_decoded': points([100, 160, 280]),
  'pipeline.packets_lost': points([0, 0, 4]),
  'reception.sample_loss': points([0, 0, 0]),
  'reception.buffer_overruns': points([0, 1, 1]),
};

const MEASUREMENTS: QualityMeasurements = {
  enabled: true,
  keepDays: 30,
  measurements: Object.keys(STORED).map((name) => ({
    name,
    unit: 'count',
    provenance: name.includes('carrier') ? 'estimate' : 'measured',
    current: true,
    lastStoredAt: stamp(NOW - 60_000),
  })),
};

interface Harness {
  readonly services: QualityServices;
  readonly getQualitySeries: ReturnType<typeof vi.fn<(query: QualitySeriesQuery) => Promise<QualitySeriesAnswer>>>;
  readonly unsubscribed: () => number;
  readonly subscribed: () => number;
  readonly push: (snapshot: MonitorSnapshot) => void;
}

function harness(measurements: QualityMeasurements = MEASUREMENTS): Harness {
  const getReceptionSettingChanges = vi.fn(() =>
    Promise.resolve({ items: [], total: 0, offset: 0, limit: 1000, from: stamp(NOW - 3_600_000), to: stamp(NOW) }),
  );
  const getQualitySeries = vi.fn((query: QualitySeriesQuery) =>
    Promise.resolve({
      bucketMinutes: 1,
      series: query.names.map((name) => ({ name, unit: null, points: STORED[name] ?? [] })),
    }),
  );
  let subscriber: SocketSubscriber<MonitorSnapshot> | null = null;
  let unsubscribed = 0;
  let subscribed = 0;
  return {
    services: {
      api: {
        getQualityMeasurements: vi.fn(() => Promise.resolve(measurements)),
        getQualitySeries: getQualitySeries,
        getReceptionSettingChanges: getReceptionSettingChanges,
      },
      socket: {
        subscribeMonitor: (next) => {
          subscribed += 1;
          subscriber = next;
          return () => {
            unsubscribed += 1;
            subscriber = null;
          };
        },
      },
    },
    getQualitySeries,
    unsubscribed: () => unsubscribed,
    subscribed: () => subscribed,
    push: (snapshot) => {
      subscriber?.onEvent({ channel: 'monitor.snapshot', data: snapshot } as never);
    },
  };
}

function snapshot(sampledAt: string, value: number, name = 'pipeline.carrier_offset_hz'): MonitorSnapshot {
  return {
    sequence: 1,
    time: sampledAt,
    degradationLevel: 'normal',
    measurements: [{ name, unit: 'hz', value, provenance: 'estimate', sampledAt, thresholds: null }],
  };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 40; i += 1) await Promise.resolve();
    // The chart is a lazily loaded module.
    await vi.dynamicImportSettled();
    for (let i = 0; i < 40; i += 1) await Promise.resolve();
  });

async function open(h: Harness, address = '/reception-quality') {
  const router = createMemoryRouter([{ path: '/reception-quality', element: <ReceptionQualityPage services={h.services} /> }], {
    initialEntries: [address],
  });
  const view = render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  return { router, ...view };
}

/** The data the last plot was given for each chart, in the order of the cards. */
function lastData(): (readonly (readonly (number | null)[])[])[] {
  return plots.filter((plot) => !plot.destroyed).map((plot) => plot.data as (readonly (number | null)[])[]);
}

function setHidden(hidden: boolean) {
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
  document.dispatchEvent(new Event('visibilitychange'));
}

beforeEach(() => {
  plots.length = 0;
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(NOW);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
  delete document.documentElement.dataset.theme;
});

describe('the chart definitions', () => {
  it('has a chart for each item of the requirement, each with its published series', () => {
    expect(CHARTS.map((chart) => chart.id)).toEqual(['lock', 'carrier', 'viterbi', 'reedSolomon', 'frames', 'packetsLost', 'snr', 'sampleLoss']);
    expect(CHARTS.filter((chart) => chart.names.length === 0)).toEqual([]);
    expect(namesOf(CHARTS)).toEqual([
      'pipeline.locked',
      'pipeline.carrier_offset_hz',
      'pipeline.channel_error_rate_percent',
      'pipeline.rs_octets_corrected',
      'pipeline.frames_decoded',
      'pipeline.packets_lost',
      'pipeline.mer_db',
      'reception.sample_loss',
      'reception.buffer_overruns',
    ]);
  });

  it('draws the rate of a counter, never a negative one after a reset, and a band as mean, minimum and maximum', () => {
    expect(ratesOf([{ time: 0, value: 10 }, { time: 10, value: 30 }, { time: 20, value: 5 }, { time: 30, value: null }])).toEqual([null, 2, null, null]);
    const carrier = CHARTS.find((chart) => chart.id === 'carrier');
    const values = new Map([['pipeline.carrier_offset_hz', [{ time: 60, min: 1, mean: 2, max: 3, last: 2.5 }]]]);
    expect(carrier && chartData(carrier, values)).toEqual([[60], [2], [1], [3]]);
    expect(currentOf([[60, 120], [null, 7]])).toBe(7);
    expect(currentOf([])).toBeNull();
  });
});

describe('the range of the history', () => {
  it('asks the last 15 minutes in one request for every chart, with maxPoints from the width', async () => {
    const h = harness();
    await open(h);
    expect(h.getQualitySeries).toHaveBeenCalledTimes(1);
    expect(h.getQualitySeries).toHaveBeenCalledWith(
      { names: namesOf(CHARTS), from: stamp(NOW - 15 * 60_000), to: stamp(NOW), maxPoints: 720 },
      expect.anything(),
    );
    expect(screen.getByRole('tab', { name: 'Live', selected: true })).toBeInTheDocument();
  });

  it('asks a longer range in one request and keeps it in the address', async () => {
    const h = harness();
    const { router } = await open(h);
    fireEvent.click(screen.getByRole('tab', { name: '7 days' }));
    await settle();
    expect(router.state.location.search).toBe('?range=7d');
    expect(h.getQualitySeries).toHaveBeenLastCalledWith(
      { names: namesOf(CHARTS), from: stamp(NOW - 7 * 86_400_000), to: stamp(NOW), maxPoints: 720 },
      expect.anything(),
    );
    expect(screen.getByText('Each point summarizes 1 minute of the history.')).toBeInTheDocument();
  });

  it('reads the range of the address and offers only the ranges the history keeps', async () => {
    const h = harness({ ...MEASUREMENTS, keepDays: 3 });
    await open(h, '/reception-quality?range=6h');
    expect(screen.getByRole('tab', { name: '6 hours', selected: true })).toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: '7 days' })).not.toBeInTheDocument();
    expect(screen.queryByRole('tab', { name: '30 days' })).not.toBeInTheDocument();
    expect(h.getQualitySeries).toHaveBeenCalledWith(expect.objectContaining({ from: stamp(NOW - 6 * 3_600_000) }), expect.anything());
  });

  it('takes the width of the charts as maxPoints, between 10 and 720', async () => {
    expect(maxPointsFor(360)).toBe(360);
    expect(maxPointsFor(5)).toBe(40);
    expect(maxPointsFor(1900)).toBe(720);
    Object.defineProperty(HTMLElement.prototype, 'clientWidth', { configurable: true, get: () => 361 });
    vi.stubGlobal(
      'ResizeObserver',
      class {
        constructor(private readonly callback: () => void) {}
        observe() {
          this.callback();
        }
        disconnect() {}
      },
    );
    const h = harness();
    await open(h);
    delete (HTMLElement.prototype as { clientWidth?: number }).clientWidth;
    expect(h.getQualitySeries).toHaveBeenLastCalledWith(expect.objectContaining({ maxPoints: 400 }), expect.anything());
  });
});

describe('the cards', () => {
  it('shows each chart with its current value and says which figures the station does not publish', async () => {
    await open(harness());
    const headings = screen.getAllByRole('heading', { level: 2 }).map((heading) => heading.textContent);
    expect(headings).toEqual([
      'Lock and pipeline state',
      'Carrier frequency offset',
      'Viterbi corrections',
      'Reed-Solomon corrections',
      'Valid frames per second',
      'Packets lost',
      'Signal-to-noise ratio',
      'Sample loss and buffer overruns',
      'Receiver setting changes',
    ]);
    // Every chart has a published series: no chart is left in the Not Implemented state.
    expect(screen.queryByText('Not Implemented')).not.toBeInTheDocument();
    expect(lastData()).toHaveLength(8);
    // The rate of the counter is the current value of the frames: (280 - 160) / 60 s = 2 per second.
    const frames = screen.getByRole('heading', { name: 'Valid frames per second' }).closest('section') as HTMLElement;
    expect(within(frames).getByText('2')).toBeInTheDocument();
    // An estimate carries its mark.
    const carrier = screen.getByRole('heading', { name: 'Carrier frequency offset' }).closest('section') as HTMLElement;
    expect(within(carrier).getByText('12.5')).toBeInTheDocument();
    expect(within(carrier).getByText(/estimated/i)).toBeInTheDocument();
  });

  it('says there is no history for a range that has none, instead of drawing an empty chart', async () => {
    const h = harness();
    h.getQualitySeries.mockImplementation((query) =>
      Promise.resolve({ bucketMinutes: 1, series: query.names.map((name) => ({ name, unit: null, points: [] })) }),
    );
    await open(h);
    expect(screen.getAllByText('No history is stored for this range yet.')).toHaveLength(8);
    expect(plots).toHaveLength(0);
  });

  it('warns when the quality history is disabled in the configuration', async () => {
    await open(harness({ ...MEASUREMENTS, enabled: false }));
    expect(screen.getByText('Quality history is off')).toBeInTheDocument();
  });

  it('shows the error of the history with a retry', async () => {
    const h = harness();
    h.getQualitySeries.mockRejectedValue(new Error('down'));
    await open(h);
    expect(screen.getAllByRole('alert').length).toBeGreaterThan(0);
  });
});

describe('live mode', () => {
  it('appends the values of the monitor channel without polling', async () => {
    const h = harness();
    await open(h);
    expect(h.subscribed()).toBe(1);
    const before = (lastData()[1] ?? [[]])[0]?.length ?? 0;
    act(() => {
      h.push(snapshot(stamp(NOW - 5_000), 20));
    });
    await settle();
    const first = lastData()[1];
    expect(first?.[0]?.length).toBe(before + 1);
    expect(first?.[1]?.at(-1)).toBe(20);
    // The same sample repeated by the monitor is taken once.
    act(() => {
      h.push(snapshot(stamp(NOW - 5_000), 20));
    });
    await settle();
    expect(lastData()[1]?.[0]?.length).toBe(before + 1);
    expect(h.getQualitySeries).toHaveBeenCalledTimes(1);
  });

  it('keeps at most 1 800 points of a series, dropping the oldest', async () => {
    const h = harness();
    await open(h);
    act(() => {
      for (let index = 0; index < LIVE_BUFFER_POINTS + 200; index += 1) {
        h.push(snapshot(new Date(NOW - 800_000 + index * 400).toISOString(), index));
      }
    });
    await settle();
    const data = lastData()[1];
    expect(data?.[0]?.length).toBe(LIVE_BUFFER_POINTS);
    expect(data?.[1]?.at(-1)).toBe(LIVE_BUFFER_POINTS + 199);
    expect(data?.[1]?.[0]).toBe(200);
  });

  it('does not subscribe in a stored range', async () => {
    const h = harness();
    await open(h, '/reception-quality?range=1h');
    expect(h.subscribed()).toBe(0);
  });

  it('pauses while the tab is hidden and loads the history again when it shows', async () => {
    const h = harness();
    await open(h);
    expect(h.subscribed()).toBe(1);
    act(() => {
      setHidden(true);
    });
    await settle();
    expect(h.unsubscribed()).toBe(1);
    act(() => {
      h.push(snapshot(stamp(NOW - 2_000), 99));
    });
    expect(h.getQualitySeries).toHaveBeenCalledTimes(1);
    act(() => {
      setHidden(false);
    });
    await settle();
    expect(h.getQualitySeries).toHaveBeenCalledTimes(2);
    expect(h.subscribed()).toBe(2);
  });
});

describe('accessibility', () => {
  for (const theme of ['light', 'dark'] as const) {
    it(`has no automated violation in the ${theme} theme`, async () => {
      document.documentElement.dataset.theme = theme;
      await open(harness({ ...MEASUREMENTS, enabled: false }));
      expect(await accessibilityViolations(document.body)).toEqual([]);
    });
  }
});

describe('receiver setting changes (task 262)', () => {
  const CHANGES = {
    items: [
      { reception: 'r1', seq: 1, changedAt: stamp(NOW - 50 * 60_000), setting: 'gain', previous: null, value: { overallDb: 20 }, actor: null },
      { reception: 'r1', seq: 2, changedAt: stamp(NOW - 50 * 60_000), setting: 'biasTee', previous: null, value: false, actor: null },
      { reception: 'r1', seq: 3, changedAt: stamp(NOW - 20 * 60_000), setting: 'gain', previous: { overallDb: 20 }, value: { overallDb: 30.5 }, actor: null },
      { reception: 'r1', seq: 4, changedAt: stamp(NOW - 10 * 60_000), setting: 'agc', previous: { mode: null }, value: { mode: 'auto' }, actor: null },
    ],
    total: 4,
    offset: 0,
    limit: 1000,
    from: stamp(NOW - 3_600_000),
    to: stamp(NOW),
  } as const;

  function withChanges(): Harness {
    const h = harness();
    (h.services.api as { getReceptionSettingChanges: unknown }).getReceptionSettingChanges = vi.fn(() => Promise.resolve(CHANGES));
    return h;
  }

  it('lists the start values and each change in words, and marks the changes on the charts', async () => {
    await open(withChanges(), '/reception-quality?range=1h');
    const card = screen.getByTestId('quality-setting-changes');
    expect(within(card).getByText(/at the start: 20 dB/)).toBeInTheDocument();
    expect(within(card).getByText(/at the start: off/)).toBeInTheDocument();
    expect(within(card).getByText(/changed from 20 dB to 30.5 dB/)).toBeInTheDocument();
    expect(within(card).getByText(/changed from off to auto/)).toBeInTheDocument();
    expect(within(card).getAllByText(/operator \(no sign-in yet\)/)).toHaveLength(4);
    // The two changes made during the reception are marked; the start values are not.
    const charts = document.querySelectorAll('.ts-chart');
    expect(charts.length).toBeGreaterThan(0);
    for (const chart of charts) expect(chart.getAttribute('data-markers')).toBe('2');
  });

  it('says so when no setting was recorded', async () => {
    await open(harness(), '/reception-quality?range=1h');
    expect(screen.getByText('No receiver setting was recorded in this range.')).toBeInTheDocument();
  });

  it('turns every recorded form of a value into words and leaves an unknown one out', () => {
    const words = { on: 'on', off: 'off', db: (value: number) => `${String(value)} dB` };
    expect(valueText('gain', { overallDb: 12 }, words)).toBe('12 dB');
    expect(valueText('gain', { preset: 'linearity', index: 5 }, words)).toBe('linearity 5');
    expect(valueText('gain', { stages: [{ stage: 'lna', db: 12, index: null }, { stage: 'vga', db: null, index: 4 }] }, words)).toBe('lna 12 dB, vga #4');
    expect(valueText('agc', { mode: null }, words)).toBe('off');
    expect(valueText('biasTee', true, words)).toBe('on');
    expect(valueText('gain', 'garbage', words)).toBeNull();
    expect(valueText('biasTee', { mode: 'x' }, words)).toBeNull();
    expect(markersOf(CHANGES.items)).toEqual([Math.floor((NOW - 20 * 60_000) / 1000), Math.floor((NOW - 10 * 60_000) / 1000)]);
  });
});
