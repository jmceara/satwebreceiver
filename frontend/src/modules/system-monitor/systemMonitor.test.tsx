// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import type { Measurement, MonitorHistory, MonitorSnapshot } from '../../api/types';
import type { SocketSubscriber } from '../../api/socket';
import { TestProviders } from '../../test/providers';
import { chartData, coreNames, volumesOf } from './charts';
import { SystemMonitorPage, type SystemMonitorServices } from './SystemMonitorPage';
import { appendPoint, capacityOf, DEFAULT_BUFFER_POINTS, MAX_BUFFER_POINTS } from './useMonitorHistory';

// uPlot draws on a canvas, which jsdom does not have: the constructor records what it is given.
const plots = vi.hoisted(() => [] as { data: unknown[][]; destroyed: boolean }[]);
vi.mock('uplot', () => {
  class Plot {
    data: unknown[][];
    destroyed = false;
    constructor(_options: unknown, data: unknown[][]) {
      this.data = data;
      plots.push(this);
    }
    setData(data: unknown[][]) {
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

const GIB = 1024 ** 3;

function measurement(name: string, unit: string, value: number | string | null, extra: Partial<Measurement> = {}): Measurement {
  return {
    name,
    unit,
    value,
    provenance: value === null ? 'unavailable' : 'measured',
    sampledAt: value === null ? null : '2026-11-10T14:03:07.000Z',
    thresholds: null,
    ...extra,
  };
}

// Synthetic values of the shape of GET /api/v1/monitor/snapshot; no real station data.
function snapshot(sequence: number, sampledAt: string, overrides: Measurement[] = [], level = 'normal'): MonitorSnapshot {
  const base: Measurement[] = [
    measurement('general.state', 'text', 'Running', { sampledAt }),
    measurement('general.uptime', 's', 93_784, { sampledAt }),
    measurement('general.os', 'text', 'Linux', { sampledAt }),
    measurement('general.version', 'text', '0.1.0', { sampledAt }),
    measurement('cpu.usage_percent', 'percent', 40, { sampledAt, thresholds: { warning: 80, error: 95 } }),
    measurement('cpu.process_percent', 'percent', 3, { sampledAt }),
    measurement('cpu.core0_percent', 'percent', 10, { sampledAt }),
    measurement('cpu.core1_percent', 'percent', 70, { sampledAt }),
    measurement('memory.used_percent', 'percent', 50, { sampledAt, thresholds: { warning: 80, error: 92 } }),
    measurement('memory.total_bytes', 'bytes', 4 * GIB, { sampledAt }),
    measurement('temperature.cpu_celsius', 'celsius', 82, { sampledAt, provenance: 'estimate', thresholds: { warning: 70, error: 80 } }),
    measurement('storage.volume0_mount', 'text', '/data', { sampledAt }),
    measurement('storage.volume0_used_percent', 'percent', 61, { sampledAt }),
    measurement('storage.logs_bytes', 'bytes', null),
  ];
  const names = new Set(overrides.map((m) => m.name));
  return { sequence, time: sampledAt, degradationLevel: level, measurements: [...base.filter((m) => !names.has(m.name)), ...overrides] };
}

const T0 = Date.parse('2026-11-10T14:00:00.000Z');
const iso = (offsetS: number) => new Date(T0 + offsetS * 1000).toISOString();

function history(name: string, capacity = 300): MonitorHistory {
  return {
    name,
    unit: 'percent',
    capacity,
    points: [0, 1, 2].map((i) => ({ time: iso(i), value: i === 1 ? null : 10 + i })),
  };
}

interface Harness {
  readonly services: SystemMonitorServices;
  readonly getHistory: ReturnType<typeof vi.fn>;
  readonly push: (value: MonitorSnapshot) => void;
  readonly subscribed: () => number;
}

function harness(first: MonitorSnapshot = snapshot(1, iso(3))): Harness {
  let subscriber: SocketSubscriber<MonitorSnapshot> | null = null;
  let subscribed = 0;
  const getHistory = vi.fn((name: string) => Promise.resolve(history(name)));
  return {
    services: {
      monitor: {
        api: { getMonitorSnapshot: vi.fn(() => Promise.resolve(first)) },
        socket: {
          subscribeMonitor: (next) => {
            subscribed += 1;
            subscriber = next;
            return () => {
              subscriber = null;
            };
          },
        },
      },
      history: { api: { getMonitorHistory: getHistory } },
    },
    getHistory,
    subscribed: () => subscribed,
    push: (value) => {
      subscriber?.onEvent({ channel: 'monitor.snapshot', data: value } as never);
    },
  };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 40; i += 1) await Promise.resolve();
    await vi.dynamicImportSettled();
    for (let i = 0; i < 40; i += 1) await Promise.resolve();
  });

function show(h: Harness, language?: 'pt-BR') {
  return render(
    <TestProviders language={language}>
      <SystemMonitorPage services={h.services} />
    </TestProviders>,
  );
}

afterEach(() => {
  plots.length = 0;
  Object.defineProperty(document, 'hidden', { configurable: true, value: false });
});

describe('System Monitor screen', () => {
  it('shows the measurements, the history charts and the sections', async () => {
    const h = harness();
    show(h);
    await settle();
    await settle();
    expect(screen.getByRole('heading', { name: 'System Monitor' })).toBeInTheDocument();
    for (const name of ['System', 'CPU', 'Memory', 'Temperature', 'Storage', 'Degradation level', 'Processing metrics']) {
      expect(screen.getByRole('heading', { name })).toBeInTheDocument();
    }
    expect(screen.getByText('1 d 02:03:04')).toBeInTheDocument();
    // CPU total and application, the cores, memory, temperature and the volume: five charts.
    expect(plots).toHaveLength(5);
    // The gap of the history is a null, never a zero.
    expect(plots[0]?.data[1]).toEqual([10, null, 12]);
    expect(screen.getByText('Normal')).toBeInTheDocument();
  });

  it('marks an estimate, shows an unavailable value as a dash and a processing area without data as Not Implemented', async () => {
    const h = harness();
    show(h);
    await settle();
    expect(screen.getByText('Not Implemented')).toBeInTheDocument();
    expect(screen.getByText(/No processing metrics are published/)).toBeInTheDocument();
    // The temperature is an estimate above its error threshold.
    expect(document.querySelector('.stat.error')).not.toBeNull();
    expect(screen.getAllByText(/estimated/i).length).toBeGreaterThan(0);
  });

  it('lists the pipeline measurements when they exist', async () => {
    const h = harness(snapshot(1, iso(3), [measurement('pipeline.packets_received', 'count', 12)]));
    show(h);
    await settle();
    expect(screen.queryByText('Not Implemented')).toBeNull();
    expect(screen.getByText('packets received')).toBeInTheDocument();
  });

  it('lists the reception measurements of the processing metrics (task 066)', async () => {
    const h = harness(snapshot(1, iso(3), [measurement('reception.samples_per_second', 'rate', 2400000)]));
    show(h);
    await settle();
    expect(screen.queryByText('Not Implemented')).toBeNull();
    expect(screen.getByText('samples per second')).toBeInTheDocument();
  });

  it('follows the monitor channel with one subscription and no polling', async () => {
    const h = harness();
    show(h);
    await settle();
    const requests = h.getHistory.mock.calls.length;
    act(() => {
      h.push(snapshot(2, iso(4)));
    });
    await settle();
    expect(h.subscribed()).toBe(1);
    expect(h.getHistory).toHaveBeenCalledTimes(requests);
    expect((plots[0]?.data[0] as number[]).length + 0).toBeGreaterThan(0);
  });

  it('pauses while the tab is hidden and loads the history again when it is shown', async () => {
    const h = harness();
    show(h);
    await settle();
    const requests = h.getHistory.mock.calls.length;
    Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    act(() => {
      h.push(snapshot(2, iso(4)));
    });
    await settle();
    expect(screen.getByText(/paused while this tab is hidden/)).toBeInTheDocument();
    expect(h.getHistory).toHaveBeenCalledTimes(requests);
    Object.defineProperty(document, 'hidden', { configurable: true, value: false });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    await settle();
    expect(h.getHistory.mock.calls.length).toBeGreaterThan(requests);
    expect(screen.queryByText(/paused while this tab is hidden/)).toBeNull();
  });

  it('says so when a measurement has no history', async () => {
    const h = harness();
    h.getHistory.mockRejectedValue(new Error('not found'));
    show(h);
    await settle();
    expect(plots).toHaveLength(0);
    expect(screen.getAllByText('The station has no history of this measurement yet.').length).toBeGreaterThan(0);
  });

  it('is available in Brazilian Portuguese', async () => {
    const h = harness(snapshot(1, iso(3), [], 'high'));
    show(h, 'pt-BR');
    await settle();
    expect(screen.getByRole('heading', { name: 'Nível de degradação' })).toBeInTheDocument();
    expect(screen.getByText('Alto')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Métricas de processamento' })).toBeInTheDocument();
  });
});

describe('bounded buffers', () => {
  it('drops the oldest points past the capacity and ignores a repeated sample', () => {
    let series = { times: [] as readonly number[], values: [] as readonly (number | null)[], capacity: 3 };
    for (let i = 0; i < 10; i += 1) series = appendPoint(series, i, i);
    series = appendPoint(series, 9, 99);
    expect(series.times).toEqual([7, 8, 9]);
    expect(series.values).toEqual([7, 8, 9]);
  });

  it('keeps the server capacity within the bound of the browser', () => {
    expect(capacityOf(0)).toBe(DEFAULT_BUFFER_POINTS);
    expect(capacityOf(100)).toBe(100);
    expect(capacityOf(1_000_000)).toBe(MAX_BUFFER_POINTS);
  });
});

describe('chart data', () => {
  it('joins the times of the lines, leaves a gap where a line has no sample and drops a line without history', () => {
    const series = new Map([
      ['a', { times: [1, 2], values: [10, 20], capacity: 5 }],
      ['b', { times: [2, 3], values: [5, null], capacity: 5 }],
    ]);
    const lines = [{ name: 'a', label: 'A' }, { name: 'b', label: 'B' }, { name: 'c', label: 'C' }];
    const { data, drawn } = chartData(lines, series);
    expect(drawn.map((line) => line.name)).toEqual(['a', 'b']);
    expect(data).toEqual([[1, 2, 3], [10, 20, null], [null, 5, null]]);
    expect(chartData(lines, new Map()).data).toEqual([]);
  });

  it('finds the cores in order and the volumes with their mount point', () => {
    const list = snapshot(1, iso(0), [measurement('cpu.core10_percent', 'percent', 1), measurement('cpu.core2_percent', 'percent', 1)]).measurements;
    expect(coreNames(list)).toEqual(['cpu.core0_percent', 'cpu.core1_percent', 'cpu.core2_percent', 'cpu.core10_percent']);
    expect(volumesOf(list)).toEqual([{ name: 'storage.volume0_used_percent', mount: '/data' }]);
  });
});
