// SPDX-License-Identifier: GPL-3.0-or-later

import { render } from '@testing-library/react';
import { expect, vi } from 'vitest';
import type { ReactElement } from 'react';
import { MemoryRouter } from 'react-router';

import type { HistoryAnswer, HistoryPoint, HistoryQuery, SeriesHistory, SeriesInfo, SeriesList } from '../../../api/metricsHistory';
import type { SocketSubscriber } from '../../../api/socket';
import type { Measurement, MonitorSnapshot } from '../../../api/types';
import { PermissionsProvider, PERMISSIONS } from '../../../app/permissions';
import { TestProviders } from '../../../test/providers';
import { PageDataProvider, type PageDataServices } from '../data/PageData';
import { WidgetServicesContext, type ContentServices, type WidgetServices } from './services';

/** Helpers of the tests of the history widgets: the history API and the monitor are mocked at the transport only. */

export function info(name: string, unit: string, kind: 'gauge' | 'counter' = 'gauge', thresholds: { warning: number; error: number } | null = null): SeriesInfo {
  return { name, unit, kind, provenance: 'measured', thresholds, oldest: '2026-12-24T09:00:00Z' };
}

export const SERIES: readonly SeriesInfo[] = [
  info('pipeline.mer_db', 'dB'),
  info('pipeline.packets_received', 'count', 'counter'),
  info('pipeline.packets_lost', 'count', 'counter'),
  info('pipeline.locked', 'count'),
  info('pipeline.running', 'count'),
  info('pipeline.sync_losses', 'count', 'counter'),
  info('cpu.usage_percent', 'percent', 'gauge', { warning: 80, error: 90 }),
  info('memory.used_percent', 'percent', 'gauge', { warning: 80, error: 90 }),
  info('temperature.cpu_celsius', 'celsius', 'gauge', { warning: 70, error: 80 }),
  info('general.uptime', 's'),
];

export const SERIES_LIST: SeriesList = { enabled: true, keepDays: 7, flushMinutes: 10, startedAt: '2026-12-24T09:00:00Z', series: SERIES };

export const point = (time: number, value: number | null): HistoryPoint => [time, value, value, value, value];

export interface SeriesSpec {
  readonly values: readonly (number | null)[];
  readonly previous?: readonly (number | null)[];
  readonly change?: number | null;
  readonly mean?: number | null;
  /** Unix seconds of the first step; the fixed start of the other tests when absent. */
  readonly start?: number;
}

const T0 = 1_766_570_400;
const STEP = 60;

export function seriesOf(name: string, unit: string, kind: 'gauge' | 'counter', spec: SeriesSpec): SeriesHistory {
  const first = spec.start ?? T0;
  const points = spec.values.map((value, index) => point(first + index * STEP, value));
  const present = spec.values.filter((value): value is number => value !== null);
  const last = present.at(-1);
  return {
    name,
    unit,
    kind,
    points,
    latest: last === undefined ? null : { time: first + (spec.values.length - 1) * STEP, value: last },
    summary: {
      min: present.length === 0 ? null : Math.min(...present),
      mean: spec.mean ?? (present.length === 0 ? null : present.reduce((a, b) => a + b, 0) / present.length),
      max: present.length === 0 ? null : Math.max(...present),
      change: spec.change === undefined ? (present.length < 2 ? null : (present.at(-1) ?? 0) - (present[0] ?? 0)) : spec.change,
    },
    previous:
      spec.previous === undefined
        ? null
        : {
            points: spec.previous.map((value, index) => point(T0 - 3600 + index * STEP, value)),
            summary: { min: 0, mean: (spec.previous.filter((value): value is number => value !== null).reduce((a, b) => a + b, 0)) / Math.max(1, spec.previous.length), max: 0, change: 0 },
          },
  };
}

export type HistoryData = Readonly<Record<string, SeriesSpec>>;

export interface Transport {
  readonly services: PageDataServices;
  readonly content: ContentServices;
  readonly getMetricsSeries: ReturnType<typeof vi.fn>;
  readonly getMetricsHistory: ReturnType<typeof vi.fn>;
  /** Pushes a snapshot of the monitor to the subscribers. */
  readonly push: (snapshot: MonitorSnapshot) => void;
  readonly queries: HistoryQuery[];
}

export function measurement(name: string, value: number | null, unit = 'count', thresholds: Measurement['thresholds'] = null): Measurement {
  return { name, unit, value, provenance: value === null ? 'unavailable' : 'measured', sampledAt: '2026-12-24T10:30:00Z', thresholds };
}

export function snapshot(measurements: readonly Measurement[], sequence = 1, time = '2026-12-24T10:30:00.000Z'): MonitorSnapshot {
  return { sequence, time, degradationLevel: 'normal', measurements: [...measurements] };
}

export function transport(options: {
  readonly list?: SeriesList | Error;
  readonly data?: HistoryData;
  readonly snapshot?: MonitorSnapshot;
  readonly content?: Partial<ContentServices['api']>;
} = {}): Transport {
  const list = options.list ?? SERIES_LIST;
  const queries: HistoryQuery[] = [];
  const subscribers = new Set<SocketSubscriber<MonitorSnapshot>>();
  const getMetricsSeries = vi.fn(() => (list instanceof Error ? Promise.reject(list) : Promise.resolve(list)));
  const getMetricsHistory = vi.fn((query: HistoryQuery): Promise<HistoryAnswer> => {
    queries.push(query);
    const known = list instanceof Error ? [] : list.series;
    return Promise.resolve({
      from: '2026-12-24T04:30:00Z',
      to: '2026-12-24T10:30:00Z',
      stepSeconds: STEP,
      tier: 'minute',
      series: query.names.map((name) => {
        const entry = known.find((candidate) => candidate.name === name);
        const spec = options.data?.[name];
        return seriesOf(name, entry?.unit ?? '', entry?.kind ?? 'gauge', spec ?? { values: [] });
      }),
    });
  });
  const current = options.snapshot ?? snapshot([]);
  const content = {
    api: {
      getProducts: vi.fn(),
      getAlerts: vi.fn(),
      getReceptions: vi.fn(),
      getSdrDevices: vi.fn(() => Promise.resolve({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices: [], drivers: [] })),
      rescanSdrDevices: vi.fn(),
      getSdrCapabilities: vi.fn(),
      probeSdrDevice: vi.fn(),
      ...options.content,
    },
    socket: { subscribe: () => () => undefined, subscribeSpectrum: () => () => undefined },
  } as unknown as ContentServices;
  return {
    services: {
      api: { getMetricsSeries, getMetricsHistory },
      monitor: {
        api: { getMonitorSnapshot: () => Promise.resolve(current) },
        socket: {
          subscribeMonitor: (subscriber) => {
            subscribers.add(subscriber);
            return () => {
              subscribers.delete(subscriber);
            };
          },
        },
      },
    },
    content,
    getMetricsSeries,
    getMetricsHistory,
    queries,
    push: (next) => {
      for (const subscriber of subscribers) subscriber.onEvent({ channel: 'monitor.snapshot', seq: next.sequence, time: next.time, dropped: 0, data: next });
    },
  };
}

/** Renders a widget with the providers of the dashboard page and the mocked transport. */
export function renderWidget(ui: ReactElement, mocked: Transport, options: { readonly granted?: readonly string[]; readonly extra?: Partial<WidgetServices> } = {}) {
  const services = { content: mocked.content, ...options.extra } as unknown as WidgetServices;
  return render(
    <TestProviders>
      <MemoryRouter>
        <PermissionsProvider granted={new Set<string>(options.granted ?? PERMISSIONS)}>
          <WidgetServicesContext.Provider value={services}>
            <PageDataProvider services={mocked.services}>{ui}</PageDataProvider>
          </WidgetServicesContext.Provider>
        </PermissionsProvider>
      </MemoryRouter>
    </TestProviders>,
  );
}

/** The recorder that stands in for uPlot: jsdom has no canvas. Use with `vi.mock('uplot', fakeUplot)`. */
export interface FakePlot {
  options: { series: { label?: string; show?: boolean; dash?: number[]; scale?: string }[]; scales: Record<string, unknown> };
  data: (number | null)[][];
  setScale: ReturnType<typeof vi.fn>;
}

export function fakeUplot(created: FakePlot[]) {
  class Plot {
    options: FakePlot['options'];
    data: FakePlot['data'];
    setScale = vi.fn();
    setSize = vi.fn();
    setData = vi.fn((data: FakePlot['data']) => {
      this.data = data;
    });
    setCursor = vi.fn();
    setSelect = vi.fn();
    valToPos = vi.fn(() => 10);
    posToVal = vi.fn(() => 1);
    destroy = vi.fn();
    select = { left: 0, width: 0, top: 0, height: 0 };
    cursor = { idx: null, left: -10 };
    constructor(options: FakePlot['options'], data: FakePlot['data']) {
      this.options = options;
      this.data = data;
      created.push(this);
    }
    static tzDate = (date: Date, zone: string) => ({ date, zone });
    static rangeNum = (min: number, max: number) => [min, max];
    static paths = { stepped: () => 'stepped', bars: () => 'bars' };
    static pxRatio = 1;
  }
  return { default: Plot };
}

/** Axe on a rendered widget in each theme (the contrast rule is checked in the real browser, jsdom has no colours). */
export async function expectAccessibleInBothThemesOf(container: Element): Promise<void> {
  const { accessibilityViolations } = await import('../../../test/axe');
  for (const theme of ['light', 'dark'] as const) {
    document.documentElement.dataset.theme = theme;
    expect(await accessibilityViolations(container), theme).toEqual([]);
  }
  delete document.documentElement.dataset.theme;
}
