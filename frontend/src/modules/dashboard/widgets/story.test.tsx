// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, screen, waitFor, within } from '@testing-library/react';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';

import sample from '../../../../../tests/data/api/system-info.json';
import type { AlertRecord } from '../../../api/alerts';
import type { PipelineList, PipelineSummary, ProductItem, SystemInfo } from '../../../api/types';
import { PERMISSIONS } from '../../../app/permissions';
import { PageActionsContext, type PageActions } from '../../../shared/widgets/pageActions';
import { PageSettingsContext } from '../../../shared/widgets/pageSettings';
import type { PageRange } from '../../../shared/widgets/types';
import { counterIncreases } from '../../../shared/charts/historyModel';
import { expectAccessibleInBothThemesOf, measurement, point, renderWidget, snapshot, transport, type FakePlot } from './historyTesting';
import NoticesWidget from './NoticesWidget';
import ReceptionTimelineWidget, { HOURS, hourlyImages } from './ReceptionTimelineWidget';
import StationStoryWidget from './StationStoryWidget';
import TimeSeriesWidget from './TimeSeriesWidget';
import type { WidgetServices } from './services';

const created = vi.hoisted(() => [] as FakePlot[]);
vi.mock('uplot', async () => (await import('./historyTesting')).fakeUplot(created));

const product = (id: string, time: string): ProductItem =>
  ({ id, satellite: 'GOES-19', channel: '13', region: null, productType: 'abi', format: 'png', status: 'complete', media: 'image', time, timeFromReception: false, widthPx: 100, heightPx: 100, bitDepth: 8, reception: null }) as ProductItem;

const instance = (name: string, satellite: string | null, state: PipelineSummary['state']['name']): PipelineSummary =>
  ({ name, plugin: 'goes-hrit', pipeline: 'hrit', source: 'd', satellite, autostart: true, state: { name: state, reason: null }, lastError: null }) as unknown as PipelineSummary;

function stationServices(list: PipelineList): Partial<WidgetServices> {
  return {
    processing: {
      pipelines: { api: { getPipelines: () => Promise.resolve(list) }, socket: { subscribe: () => () => undefined } },
      monitor: undefined as never,
    },
    overview: {
      api: { getSystemInfo: () => Promise.resolve(sample as SystemInfo) },
      socket: { subscribeSystemStatus: () => () => undefined },
    },
  };
}

const newest = (items: readonly ProductItem[]) => ({ getProducts: vi.fn(() => Promise.resolve({ items, total: items.length, offset: 0, limit: 1, nextCursor: null })) });

describe('the station story', () => {
  const story = <StationStoryWidget />;
  const readings = snapshot([measurement('pipeline.images_received', 12), measurement('pipeline.mer_db', 11.2, 'dB')]);

  it('shows the newest image as a link to the viewer, the state of each pipeline and the figures the station reports', async () => {
    const content = newest([product('p1', '2026-12-24T10:00:00Z')]);
    const mocked = transport({ snapshot: readings, content });
    const { container } = renderWidget(story, mocked, { extra: stationServices({ instances: [instance('goes', 'GOES-19', 'Running')] }) });
    const link = await screen.findByRole('link', { name: /Open GOES-19 Channel 13 in the Image Viewer/ });
    expect(link).toHaveAttribute('href', '/image-viewer?product=p1');
    expect(container.querySelector('img')).toHaveAttribute('src', '/api/v1/products/p1/thumbnail');
    expect(content.getProducts).toHaveBeenCalledWith({ media: 'image', limit: 1, offset: 0 }, expect.anything());
    const pipelines = await screen.findByRole('list', { name: 'Receiving pipelines' });
    expect(pipelines).toHaveTextContent('GOES-19');
    expect(pipelines).toHaveTextContent('Running');
    await waitFor(() => {
      expect(screen.getByText('Images received').nextElementSibling).toHaveTextContent('12');
    });
    expect(screen.getByText('Signal quality (MER)').nextElementSibling).toHaveTextContent('11.2');
    expect(screen.getByText('Station up for').nextElementSibling).not.toHaveTextContent('—');
    await expectAccessibleInBothThemesOf(container);
  });

  it('says so when there is no pipeline and no image, and shows a dash for a figure the station does not report', async () => {
    const mocked = transport({ snapshot: snapshot([]), content: newest([]) });
    renderWidget(story, mocked, { extra: stationServices({ instances: [] }) });
    expect(await screen.findByText('No receiving pipeline is set up.')).toBeInTheDocument();
    expect(await screen.findByText('No image yet')).toBeInTheDocument();
    await waitFor(() => {
      expect(screen.getByText('Images received').nextElementSibling).toHaveTextContent('—');
    });
  });

  it('asks for no image without the permission to see images', async () => {
    const content = newest([product('p1', '2026-12-24T10:00:00Z')]);
    renderWidget(story, transport({ snapshot: readings, content }), {
      granted: PERMISSIONS.filter((permission) => permission !== 'images.view'),
      extra: stationServices({ instances: [instance('goes', 'GOES-19', 'Running')] }),
    });
    expect(await screen.findByRole('list', { name: 'Receiving pipelines' })).toBeInTheDocument();
    expect(content.getProducts).not.toHaveBeenCalled();
    expect(screen.queryByRole('link', { name: /Image Viewer/ })).toBeNull();
  });

  it('lists three pipelines and counts the others', async () => {
    const many = ['a', 'b', 'c', 'd', 'e'].map((name) => instance(name, `SAT-${name}`, 'Stopped'));
    renderWidget(story, transport({ snapshot: readings, content: newest([]) }), { extra: stationServices({ instances: many }) });
    const list = await screen.findByRole('list', { name: 'Receiving pipelines' });
    expect(within(list).getAllByRole('listitem')).toHaveLength(4);
    expect(list).toHaveTextContent('and 2 more');
  });
});

describe('the reception timeline', () => {
  const NOW = Date.UTC(2026, 11, 24, 10, 30) / 1000;
  const hour = (offset: number) => Math.floor(NOW / 3600) * 3600 - offset * 3600;

  it('counts the increase of the counter in each of the last 24 hours, and leaves an hour without values unknown', () => {
    const points = [point(hour(2) + 600, 10), point(hour(2) + 1200, 13), point(hour(1) + 600, 13), point(hour(1) + 1200, 20), point(hour(0) + 600, null)];
    expect(counterIncreases(points).values).toEqual([null, 3, 0, 7, null]);
    const buckets = hourlyImages(points, NOW);
    expect(buckets).toHaveLength(HOURS);
    expect(buckets.at(-1)?.start).toBe(hour(0));
    expect(buckets.at(-3)?.images).toBe(3);
    expect(buckets.at(-2)?.images).toBe(7);
    expect(buckets.at(-1)?.images).toBeNull();
    expect(buckets[0]?.images).toBeNull();
  });

  it('never counts a restart of the counter as negative images', () => {
    const points = [point(hour(1) + 60, 50), point(hour(1) + 120, 4), point(hour(1) + 180, 6)];
    expect(hourlyImages(points, NOW).at(-2)?.images).toBe(2);
  });

  /** The answer of the mock ends at 10:30 UTC on 2026-12-24; the steps are placed in its last minutes. */
  const TO = Date.UTC(2026, 11, 24, 10, 30) / 1000;
  const timeline = <ReceptionTimelineWidget />;
  it('draws 24 bars with a text summary and a table of the hours, from the real history', async () => {
    const mocked = transport({ data: { 'pipeline.images_received': { values: [1, 3, 3, 8, 8, 9], start: TO - 600 } }, list: { enabled: true, keepDays: 7, flushMinutes: 10, startedAt: 'x', series: [{ name: 'pipeline.images_received', unit: 'count', kind: 'counter', provenance: 'measured', thresholds: null, oldest: 'x' }] } });
    const { container } = renderWidget(timeline, mocked);
    const chart = await screen.findByRole('img', { name: /Images received in each hour of the last 24 hours/ });
    expect(chart.querySelectorAll('rect')).toHaveLength(HOURS);
    expect(chart).toHaveAccessibleName(/8 in all/);
    expect(screen.getByRole('table', { name: 'Images received in each hour of the last 24 hours' })).toBeInTheDocument();
    expect(mocked.queries[0]).toMatchObject({ names: ['pipeline.images_received'], range: '24h' });
    await expectAccessibleInBothThemesOf(container);
  });

  it('says so when the history has no values, when the station keeps no series and when the history is not there', async () => {
    const empty = transport({ data: { 'pipeline.images_received': { values: [] } }, list: { enabled: true, keepDays: 7, flushMinutes: 10, startedAt: 'x', series: [{ name: 'pipeline.images_received', unit: 'count', kind: 'counter', provenance: 'measured', thresholds: null, oldest: 'x' }] } });
    const view = renderWidget(timeline, empty);
    expect(await screen.findByText('The station has no count of images for the last 24 hours yet.')).toBeInTheDocument();
    view.unmount();
    renderWidget(timeline, transport({ list: new Error('x') }));
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('the notices', () => {
  const alert = (id: string, severity: AlertRecord['severity'], source: string): AlertRecord =>
    ({ id, rule: 'r', source, condition: 'above', threshold: 1, severity, subjects: [], subjectCount: 0, value: 1, occurrences: 1, state: 'active', since: '2026-12-24T10:00:00Z', raised: '2026-12-24T10:00:00Z', repeated: null, repeats: 0, ended: null, acknowledged: null });

  it('lists the active alerts with their severity in words and where to go for the rest', async () => {
    const getAlerts = vi.fn(() => Promise.resolve({ items: [alert('1', 'critical', 'system.temperature'), alert('2', 'warning', 'unknown.source')], total: 5, offset: 0, limit: 6, now: 'x' }));
    const { container } = renderWidget(<NoticesWidget />, transport({ content: { getAlerts } }));
    const list = await screen.findByRole('list', { name: 'Active alerts' });
    expect(getAlerts).toHaveBeenCalledWith({ state: 'active', limit: 6 }, expect.anything());
    const items = within(list).getAllByRole('listitem');
    expect(items[0]).toHaveTextContent('Critical');
    expect(items[1]).toHaveTextContent('unknown.source');
    expect(screen.getByText(/3 more active/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the alerts' })).toHaveAttribute('href', '/alerts');
    await expectAccessibleInBothThemesOf(container);
  });

  it('says that nothing needs attention when no alert is active', async () => {
    const getAlerts = vi.fn(() => Promise.resolve({ items: [], total: 0, offset: 0, limit: 6, now: 'x' }));
    renderWidget(<NoticesWidget />, transport({ content: { getAlerts } }));
    expect(await screen.findByText('No active alerts')).toBeInTheDocument();
  });
});

describe('a chart on a page with its own range', () => {
  const actionsOf = (saveOptions: PageActions['saveOptions']): PageActions => ({ pinnedSeries: new Set(), pinSeries: () => undefined, unpinSeries: () => undefined, saveOptions, setRange: () => undefined });

  /** A page that holds the range, as the engine does, with a button that changes it. */
  function Page({ actions }: { readonly actions: PageActions }) {
    const [range, setRange] = useState<PageRange>('24h');
    return (
      <PageSettingsContext.Provider value={{ range }}>
        <PageActionsContext.Provider value={actions}>
          <button
            type="button"
            onClick={() => {
              setRange('15m');
            }}
          >
            Page to 15 min
          </button>
          <TimeSeriesWidget id="t" options={{ chart: 'packets' }} deviceClass="pc" editing={false} />
        </PageActionsContext.Provider>
      </PageSettingsContext.Provider>
    );
  }

  it('follows the range of the page, holds a choice made on the chart until the page range changes, and saves the type and the legend', async () => {
    const mocked = transport({ data: { 'pipeline.packets_received': { values: [1, 2, 3] }, 'pipeline.packets_lost': { values: [0, 1, 1] } } });
    const saved: unknown[] = [];
    renderWidget(
      <Page
        actions={actionsOf((id, patch) => {
          saved.push([id, patch]);
        })}
      />,
      mocked,
    );
    await screen.findByRole('group', { name: 'Time range' });
    expect(screen.getByRole('button', { name: '24 h' })).toHaveAttribute('aria-pressed', 'true');
    expect(mocked.queries.at(-1)?.range).toBe('24h');

    fireEvent.click(screen.getByRole('button', { name: '1 h' }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '1 h' })).toHaveAttribute('aria-pressed', 'true');
    });
    fireEvent.click(screen.getByRole('button', { name: 'Page to 15 min' }));
    await waitFor(() => {
      expect(screen.getByRole('button', { name: '15 min' })).toHaveAttribute('aria-pressed', 'true');
    });
    expect(mocked.queries.at(-1)?.range).toBe('15m');

    fireEvent.change(screen.getByRole('combobox', { name: 'Chart type' }), { target: { value: 'bars' } });
    expect(saved).toContainEqual(['t', { kind: 'bars' }]);
    fireEvent.click(await screen.findByRole('button', { name: /^Packets lost/ }));
    expect(saved.at(-1)).toEqual(['t', { hiddenSeries: ['pipeline.packets_lost'] }]);
  });
});
