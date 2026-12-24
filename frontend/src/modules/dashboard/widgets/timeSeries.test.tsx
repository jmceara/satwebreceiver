// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../../api/errors';
import { expectAccessibleInBothThemesOf, measurement, renderWidget, snapshot, transport, type FakePlot } from './historyTesting';
import TimeSeriesWidget, { seriesOf } from './TimeSeriesWidget';

const created = vi.hoisted(() => [] as FakePlot[]);
vi.mock('uplot', async () => (await import('./historyTesting')).fakeUplot(created));

const chart = (options: Record<string, string | readonly string[]> = {}) => <TimeSeriesWidget id="t" options={{ chart: 'packets', ...options }} deviceClass="pc" editing={false} />;

const DATA = {
  'pipeline.packets_received': { values: [10, 20, 35, 50], previous: [5, 12, 20, 30] },
  'pipeline.packets_lost': { values: [0, 1, 1, 4] },
};

beforeEach(() => {
  created.length = 0;
});

describe('the time-series chart', () => {
  it('draws the series of the chosen preset from the history of the range, with controls', async () => {
    const mocked = transport({ data: DATA });
    renderWidget(chart(), mocked);
    await waitFor(() => {
      expect(created.length).toBeGreaterThan(0);
    });
    const plot = created.at(-1) as FakePlot;
    expect(plot.options.series.map((entry) => entry.label)).toEqual(['UTC', 'Packets received (increase per step)', 'Packets lost (increase per step)']);
    expect(plot.data[1]).toEqual([null, 10, 15, 15]);
    expect(mocked.queries).toEqual([{ names: ['pipeline.packets_received', 'pipeline.packets_lost'], range: '6h', compare: true, maxPoints: 360 }]);
    expect(screen.getByRole('group', { name: 'Time range' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: '6 h' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByRole('button', { name: /Pause/ })).toBeInTheDocument();
    expect(screen.getByText(/A counter is drawn as its increase/)).toBeInTheDocument();
  });

  it('changes the range with one new request and cannot compare 7 days', async () => {
    const user = userEvent.setup();
    const mocked = transport({ data: DATA });
    renderWidget(chart(), mocked);
    await screen.findByRole('button', { name: '1 h' });
    await user.click(screen.getByRole('button', { name: '1 h' }));
    await waitFor(() => {
      expect(mocked.queries.map((query) => query.range)).toEqual(['6h', '1h']);
    });
    await user.click(screen.getByRole('button', { name: '7 d' }));
    await waitFor(() => {
      expect(mocked.queries.at(-1)).toMatchObject({ range: '7d', compare: false });
    });
    const compare = screen.getByRole('switch', { name: 'Compare with the previous period' });
    expect(compare).toBeDisabled();
    expect(screen.getByText(/the station keeps 7 days/)).toBeInTheDocument();
  });

  it('draws the previous period dashed when compare is on', async () => {
    const user = userEvent.setup();
    renderWidget(chart(), transport({ data: DATA }));
    await user.click(await screen.findByRole('switch', { name: 'Compare with the previous period' }));
    await waitFor(() => {
      const plot = created.at(-1) as FakePlot;
      expect(plot.options.series.some((entry) => entry.dash !== undefined)).toBe(true);
    });
  });

  it('switches a series off from the legend, keeping the legend as buttons', async () => {
    const user = userEvent.setup();
    renderWidget(chart(), transport({ data: DATA }));
    const toggle = await screen.findByRole('button', { name: /^Packets lost \(increase per step\)/ });
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    await waitFor(() => {
      expect((created.at(-1) as FakePlot).options.series.at(-1)?.show).toBe(false);
    });
  });

  it('shows the same values as a table, newest first, and a text summary for assistive technology', async () => {
    const user = userEvent.setup();
    const { container } = renderWidget(chart(), transport({ data: DATA }));
    await screen.findByRole('group', { name: /use the arrow keys/ });
    expect(container.querySelector('.visually-hidden')?.textContent).toBeDefined();
    await user.selectOptions(screen.getByRole('combobox', { name: 'Chart type' }), 'table');
    const table = await screen.findByRole('table');
    const rows = within(table).getAllByRole('row');
    expect(rows).toHaveLength(5);
    expect(within(rows[1] as HTMLElement).getAllByRole('cell')[0]).toHaveTextContent('15');
  });

  it('pauses without losing what is shown, and reads the range again on resume', async () => {
    const user = userEvent.setup();
    const mocked = transport({ data: DATA, snapshot: snapshot([measurement('pipeline.packets_received', 60)]) });
    renderWidget(chart(), mocked);
    await user.click(await screen.findByRole('button', { name: /Pause/ }));
    expect(screen.getByText(/Paused: the chart no longer follows/)).toBeInTheDocument();
    const before = mocked.queries.length;
    await user.click(screen.getByRole('button', { name: /Resume/ }));
    await waitFor(() => {
      expect(mocked.queries.length).toBe(before + 1);
    });
    expect(screen.queryByText(/Paused: the chart/)).toBeNull();
  });

  it('opens the zoom window, zooms with the buttons and resets', async () => {
    const user = userEvent.setup();
    renderWidget(chart(), transport({ data: DATA }));
    await user.click(await screen.findByRole('button', { name: 'Zoom' }));
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    const reset = await screen.findByRole('button', { name: 'Reset zoom' });
    await waitFor(() => {
      expect((created.at(-1) as FakePlot).setScale).toHaveBeenCalledWith('x', expect.objectContaining({ min: expect.any(Number) as number }));
    });
    await user.click(reset);
    expect(screen.queryByRole('button', { name: 'Reset zoom' })).toBeNull();
  });

  it('moves the cursor with the arrow keys and announces the values', async () => {
    renderWidget(chart(), transport({ data: DATA }));
    const plot = await screen.findByRole('group', { name: /use the arrow keys/ });
    plot.focus();
    fireEvent.keyDown(plot, { key: 'ArrowLeft' });
    expect(await screen.findByText(/Packets received \(increase per step\): 15/)).toBeInTheDocument();
  });

  it('puts a second unit on its own axis', async () => {
    renderWidget(chart({ chart: 'custom', series: ['pipeline.mer_db', 'pipeline.packets_lost'] }), transport({ data: { 'pipeline.mer_db': { values: [8, 9] }, ...DATA } }));
    await waitFor(() => {
      expect(created.length).toBeGreaterThan(0);
    });
    expect((created.at(-1) as FakePlot).options.series.map((entry) => entry.scale)).toEqual([undefined, undefined, 'y2']);
  });

  it('says what is missing for a series the station keeps no history of', async () => {
    renderWidget(chart({ chart: 'custom', series: ['pipeline.mer_db', 'no.such'] }), transport({ data: { 'pipeline.mer_db': { values: [8, 9] } } }));
    expect(await screen.findByText('The station keeps no history of: no.such.')).toBeInTheDocument();
  });

  it('asks to choose the series when a custom chart has none, and draws nothing', async () => {
    renderWidget(chart({ chart: 'custom', series: [] }), transport());
    expect(await screen.findByText('No series chosen')).toBeInTheDocument();
    expect(created).toHaveLength(0);
  });

  it('says that there are no values when the range is empty', async () => {
    renderWidget(chart({ chart: 'signal' }), transport({ data: { 'pipeline.mer_db': { values: [null, null] } } }));
    expect(await screen.findByText('No values were recorded in this range yet.')).toBeInTheDocument();
  });

  it('has the standard Not Implemented state on a station without history', async () => {
    renderWidget(chart(), transport({ list: new ApiClientError({ kind: 'api', code: 'api.not_implemented', message: 'x', status: 501 }) }));
    expect(await screen.findByText('This widget is not available in this version yet.')).toBeInTheDocument();
  });

  it('says that the history is switched off', async () => {
    renderWidget(chart(), transport({ list: { enabled: false, keepDays: 7, flushMinutes: 10, startedAt: '2026-12-24T09:00:00Z', series: [] } }));
    expect(await screen.findByText('The history is switched off')).toBeInTheDocument();
  });

  it('is accessible in both themes', async () => {
    const { container } = renderWidget(chart(), transport({ data: DATA }));
    await screen.findByRole('group', { name: /use the arrow keys/ });
    await act(async () => {
      await Promise.resolve();
    });
    await expectAccessibleInBothThemesOf(container);
  });
});

describe('the series of a chart', () => {
  it('come from the preset, or from the series option of a custom chart', () => {
    expect(seriesOf({ chart: 'host' })).toEqual(['cpu.usage_percent', 'memory.used_percent']);
    expect(seriesOf({ chart: 'custom', series: ['a.b'] })).toEqual(['a.b']);
    expect(seriesOf({ chart: 'custom' })).toEqual([]);
    expect(seriesOf({})).toEqual(['pipeline.mer_db']);
  });
});
