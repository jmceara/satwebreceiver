// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, waitFor } from '@testing-library/react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { buildOptions, type ChartSeries, cleanRange, formatUtc, plainRange, plainStep, TimeSeriesChart, withAlpha } from './TimeSeriesChart';

// uPlot draws on a canvas, which jsdom does not have: the constructor is replaced by a recorder.
const created = vi.hoisted(() => [] as FakePlot[]);

interface FakePlot {
  options: Record<string, unknown>;
  data: unknown;
  host: HTMLElement;
  setSize: ReturnType<typeof vi.fn>;
  setData: ReturnType<typeof vi.fn>;
  setScale: ReturnType<typeof vi.fn>;
  destroy: ReturnType<typeof vi.fn>;
}

vi.mock('uplot', () => {
  class Plot {
    options: Record<string, unknown>;
    data: unknown;
    host: HTMLElement;
    setSize = vi.fn();
    setData = vi.fn();
    setScale = vi.fn();
    destroy = vi.fn();
    constructor(options: Record<string, unknown>, data: unknown, host: HTMLElement) {
      this.options = options;
      this.data = data;
      this.host = host;
      created.push(this);
    }
    static tzDate = (date: Date, zone: string) => ({ date, zone });
    static rangeNum = (min: number, max: number) => [min, max];
    static paths = { stepped: () => 'stepped-path' };
  }
  return { default: Plot };
});

const SERIES: readonly ChartSeries[] = [
  { name: 'a', label: 'Offset', unit: 'Hz', color: '--acc-info', kind: 'band' },
  { name: 'b', label: 'State', unit: '', color: '--acc-success', kind: 'step' },
  { name: 'c', label: 'Count', unit: '/s', color: '--acc-error', kind: 'line' },
];
const DATA = [[1, 2, 3], [1, 2, 3], [0, 1, 2], [2, 3, 4], [0, 1, 0], [5, 6, 7]];

let resizeCallback: (() => void) | null = null;
const observed: Element[] = [];
let disconnects = 0;

beforeEach(() => {
  created.length = 0;
  resizeCallback = null;
  observed.length = 0;
  disconnects = 0;
  vi.stubGlobal(
    'ResizeObserver',
    class {
      constructor(callback: () => void) {
        resizeCallback = callback;
      }
      observe(element: Element) {
        observed.push(element);
      }
      disconnect() {
        disconnects += 1;
      }
    },
  );
  document.documentElement.style.setProperty('--acc-info', '#102030');
  document.documentElement.style.setProperty('--acc-success', '#00ff00');
  document.documentElement.style.setProperty('--acc-error', '#ff0000');
  document.documentElement.style.setProperty('--text-muted', '#777777');
  document.documentElement.style.setProperty('--border', '#dddddd');
});

afterEach(() => {
  vi.unstubAllGlobals();
  for (const token of ['--acc-info', '--acc-success', '--acc-error', '--text-muted', '--border']) {
    document.documentElement.style.removeProperty(token);
  }
  delete document.documentElement.dataset.theme;
});

describe('TimeSeriesChart options', () => {
  it('builds one plot with the series, a band between minimum and maximum and the legend below', () => {
    render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" height={200} />);
    expect(created).toHaveLength(1);
    const plot = created[0];
    expect(plot?.options['height']).toBe(200);
    // Time axis, the band (mean, minimum, maximum), the step and the line.
    const series = plot?.options['series'] as { label?: string; stroke?: string; paths?: unknown }[];
    expect(series.map((entry) => entry.label)).toEqual(['UTC', 'Offset', 'Offset (min)', 'Offset (max)', 'State', 'Count']);
    expect(series[4]?.paths).toBe('stepped-path');
    expect(plot?.options['bands']).toEqual([{ series: [3, 2], fill: 'rgba(16, 32, 48, 0.18)' }]);
    expect(plot?.data).toBe(DATA);
  });

  it('writes the time axis in UTC with the zone', () => {
    render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    const options = created[0]?.options as { tzDate: (seconds: number) => { zone: string }; series: { value?: (...args: unknown[]) => string }[]; axes: { label?: string }[] };
    expect(options.tzDate(0).zone).toBe('Etc/UTC');
    expect(options.axes[0]?.label).toBe('UTC');
    expect(options.series[0]?.value?.({}, Date.UTC(2026, 10, 14, 12, 30, 5) / 1000)).toBe('2026-11-14 12:30:05 UTC');
    expect(formatUtc(null)).toBe('');
  });

  it('takes the colours from the tokens of the page', () => {
    render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    const options = created[0]?.options as { series: { stroke?: string }[]; axes: { stroke?: string; grid?: { stroke?: string } }[] };
    expect(options.series[1]?.stroke).toBe('#102030');
    expect(options.series[4]?.stroke).toBe('#00ff00');
    expect(options.series[5]?.stroke).toBe('#ff0000');
    expect(options.axes[0]?.stroke).toBe('#777777');
    expect(options.axes[1]?.grid?.stroke).toBe('#dddddd');
  });

  it('fixes the ends of the vertical axis that are given and leaves the others to the data', () => {
    const options = buildOptions({ series: SERIES, width: 300, height: 100, yRange: [0, null], color: () => '#000000' });
    const range = (options.scales?.['y'] as { range: (u: unknown, min: number, max: number) => [number, number] }).range;
    expect(range({}, 3, 9)).toEqual([0, 9]);
    expect(buildOptions({ series: [], width: 1, height: 1, yRange: undefined, color: () => '#000000' }).scales?.['y']).toEqual({});
  });

  it('keeps a notation that is not #rrggbb as it is', () => {
    expect(withAlpha('red', 0.5)).toBe('red');
    expect(withAlpha('#ffffff', 0.5)).toBe('rgba(255, 255, 255, 0.5)');
  });
});

describe('TimeSeriesChart life cycle', () => {
  it('follows the width of its container', () => {
    render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" height={150} />);
    expect(observed).toHaveLength(1);
    const host = observed[0] as HTMLElement;
    Object.defineProperty(host, 'clientWidth', { configurable: true, value: 412 });
    act(() => {
      resizeCallback?.();
    });
    expect(created[0]?.setSize).toHaveBeenCalledWith({ width: 412, height: 150 });
  });

  it('gives the new data to the plot it has, without creating another', () => {
    const { rerender } = render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    const next = [[1], [1], [0], [2], [0], [5]];
    rerender(<TimeSeriesChart series={SERIES} data={next} label="Chart" />);
    expect(created).toHaveLength(1);
    expect(created[0]?.setData).toHaveBeenLastCalledWith(next, true);
  });

  it('gives a single point an axis of a minute around it', () => {
    const single = [[1000], [1], [0], [2], [0], [5]];
    render(<TimeSeriesChart series={SERIES} data={single} label="Chart" />);
    expect(created[0]?.setScale).toHaveBeenCalledWith('x', { min: 970, max: 1030 });
    const { rerender } = render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    rerender(<TimeSeriesChart series={SERIES} data={single} label="Chart" />);
    expect(created[1]?.setScale).toHaveBeenCalledWith('x', { min: 970, max: 1030 });
  });

  it('destroys the plot and stops observing when it is removed', () => {
    const { unmount } = render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    unmount();
    expect(created[0]?.destroy).toHaveBeenCalledTimes(1);
    expect(disconnects).toBeGreaterThan(0);
  });

  it('builds the plot again with the colours of the new theme', async () => {
    render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    expect(created).toHaveLength(1);
    document.documentElement.style.setProperty('--acc-info', '#abcdef');
    act(() => {
      document.documentElement.dataset.theme = 'dark';
    });
    await waitFor(() => {
      expect(created).toHaveLength(2);
    });
    expect(created[0]?.destroy).toHaveBeenCalledTimes(1);
    const series = created[1]?.options['series'] as { stroke?: string }[];
    expect(series[1]?.stroke).toBe('#abcdef');
  });

  it('reports the number of points for the tests of the screens', () => {
    const { container } = render(<TimeSeriesChart series={SERIES} data={DATA} label="Chart" />);
    expect(container.querySelector('[data-points]')?.getAttribute('data-points')).toBe('3');
    expect(container.querySelector('[role="group"]')?.getAttribute('aria-label')).toBe('Chart');
  });
});

describe('the axis of the clean look', () => {
  it('ends on a line of its grid, and stands areas and bars on zero', () => {
    expect(cleanRange(4.6, 6.4, false)).toEqual([4.5, 6.5]);
    expect(cleanRange(500, 914, true)).toEqual([0, 1000]);
    expect(cleanRange(-22.427, -22.391, false)).toEqual([-22.43, -22.39]);
    for (const [low, high] of [[0.3, 97], [11.9, 13.2], [29.62, 29.7], [-899, -701]] as const) {
      const [from, to] = cleanRange(low, high, false);
      const step = plainStep(from, to);
      expect(from).toBeLessThanOrEqual(low);
      expect(to).toBeGreaterThanOrEqual(high);
      for (const end of [from, to]) expect(Math.abs(end / step - Math.round(end / step)), String(end)).toBeLessThan(1e-6);
    }
  });

  it('has a height for a constant, for nothing at all, and comes back from a value that is not a number', () => {
    expect(cleanRange(5, 5, false)[1]).toBeGreaterThan(5);
    expect(cleanRange(null, null, true)).toEqual([0, 1]);
    expect(cleanRange(Number.NaN, Number.NaN, false)).toHaveLength(2);
  });
});

describe('the axes of the plain look', () => {
  it('has about four lines at round steps', () => {
    expect(plainStep(4.6, 6.4)).toBe(0.5);
    expect(plainStep(0, 2590)).toBe(1000);
    expect(plainStep(0, 1000)).toBe(250);
    expect(plainStep(5, 5)).toBe(1);
  });

  it('gives the values some room, and stands areas and bars on zero', () => {
    expect(plainRange(5, 6, false)).toEqual([4.92, 6.08]);
    expect(plainRange(5, 10, true)).toEqual([0, 10.8]);
    expect(plainRange(-25, -20, true)).toEqual([-27, 0]);
    expect(plainRange(null, null, false)).toEqual([0, 1.08]);
  });
});
