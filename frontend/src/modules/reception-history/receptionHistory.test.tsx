// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isReceptionDetail, isReceptionFacets, isReceptionList, isReceptionsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import {
  RECEPTIONS_CHANNEL,
  type ProductItem,
  type ProductList,
  type Reception,
  type ReceptionDetail,
  type ReceptionFacets,
  type ReceptionList,
  type ReceptionsChanged,
} from '../../api/types';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ReceptionHistoryPage } from './ReceptionHistoryPage';
import {
  EXPORT_ROW_LIMIT,
  exportUrl,
  activeFilterCount,
  apiQuery,
  clockOffsetMs,
  DEFAULT_VIEW,
  durationMs,
  formatDuration,
  parseView,
  validDay,
  viewParams,
} from './receptionHistory';
import { NOTICE_THROTTLE_MS, type ReceptionServices } from './useReceptionHistory';

// Synthetic fixtures of the shape of GET /api/v1/receptions (the backend contract test is
// crates/swr-api/tests/receptions.rs); no real station data.
const NO_STATISTICS = {
  packetsReceived: null,
  packetsLost: null,
  decodingErrors: null,
  filesReconstructed: null,
  imagesReceived: null,
  sampleLoss: null,
  bufferOverruns: null,
  quality: null,
};

function reception(n: number, changes: Partial<Reception> = {}): Reception {
  return {
    id: `r${String(n)}`,
    instance: 'main',
    startedAt: `2026-11-14T${String(10 + n).padStart(2, '0')}:00:00.000Z`,
    endedAt: `2026-11-14T${String(10 + n).padStart(2, '0')}:30:00.000Z`,
    endedAtIsCheckpoint: false,
    inProgress: false,
    endReason: 'stopped',
    endDetail: null,
    lastCheckpointAt: `2026-11-14T${String(10 + n).padStart(2, '0')}:30:00.000Z`,
    satellite: 'goes-19',
    satelliteVersion: 2,
    plugin: 'goes-hrit',
    pluginVersion: '0.1.0',
    pipeline: 'goes-hrit-lrit',
    pipelineVersion: '1.0.0',
    source: { kind: 'device', playback: false, id: 'rtlsdr:sn:1', model: 'RTL2838', serial: '1' },
    frequencyHz: 1_694_100_000,
    sampleRateHz: 2_400_000,
    statistics: {
      packetsReceived: 120,
      packetsLost: 0,
      decodingErrors: null,
      filesReconstructed: 4,
      imagesReceived: 2,
      sampleLoss: null,
      bufferOverruns: 3,
      quality: { indicator: 'mer_db', samples: 5, min: 5.5, avg: 7, max: 8.5 },
    },
    productCount: 2,
    ...changes,
  };
}

const RUNNING = reception(3, {
  endedAt: null,
  inProgress: true,
  endReason: null,
  lastCheckpointAt: null,
  statistics: NO_STATISTICS,
  productCount: 0,
  source: { kind: 'playback', playback: true, id: 'file:sn:noaa', model: null, serial: null },
});
const INTERRUPTED = reception(2, {
  endReason: 'interrupted',
  endedAtIsCheckpoint: true,
  endedAt: '2026-11-14T12:10:00.000Z',
});
const NEVER_CHECKPOINTED = reception(4, { endReason: 'interrupted', endedAt: null, statistics: NO_STATISTICS });
const FAILED = reception(1, { endReason: 'error', endDetail: 'pipeline.source_lost' });

const NOW = '2026-11-14T13:30:00.000Z';

function listOf(items: readonly Reception[], total = items.length, offset = 0, limit = 25): ReceptionList {
  return { items, total, offset, limit, now: NOW };
}

const FACETS: ReceptionFacets = { satellites: ['goes-18', 'goes-19'], pipelines: ['goes-hrit-lrit'] };

function product(n: number): ProductItem {
  return {
    id: n.toString(16).padStart(32, '0'),
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: `2026-11-14T11:0${String(n)}:00.000Z`,
    timeFromReception: false,
    widthPx: 10,
    heightPx: 20,
    bitDepth: 16,
    reception: 'r1',
    sizeBytes: 100,
    indexedAt: '2026-11-14T11:30:00.000Z',
  };
}

interface Harness {
  readonly services: ReceptionServices;
  readonly list: ReturnType<typeof vi.fn<ReceptionServices['api']['getReceptions']>>;
  readonly one: ReturnType<typeof vi.fn<ReceptionServices['api']['getReception']>>;
  readonly products: ReturnType<typeof vi.fn<ReceptionServices['api']['getReceptionProducts']>>;
  readonly notify: (data: ReceptionsChanged) => void;
  readonly unsubscribed: () => boolean;
  readonly socket: SocketClient;
}

function harness(
  items: readonly Reception[] | Error,
  options: { readonly total?: number; readonly detail?: Reception | Error; readonly products?: readonly ProductItem[] } = {},
): Harness {
  const list = vi.fn<ReceptionServices['api']['getReceptions']>((query) =>
    items instanceof Error
      ? Promise.reject(items)
      : Promise.resolve(listOf(items, options.total ?? items.length, query.offset, query.limit)),
  );
  const one = vi.fn<ReceptionServices['api']['getReception']>(() => {
    const found = options.detail;
    if (found instanceof Error) return Promise.reject(found);
    return Promise.resolve<ReceptionDetail>({ reception: found ?? reception(1), now: NOW });
  });
  const shown = options.products ?? [];
  const productsOf = vi.fn<ReceptionServices['api']['getReceptionProducts']>((_id, page) =>
    Promise.resolve<ProductList>({
      items: shown.slice(page.offset, page.offset + page.limit),
      total: shown.length,
      offset: page.offset,
      limit: page.limit,
      nextCursor: null,
    }),
  );
  const listeners = new Set<(data: ReceptionsChanged) => void>();
  const base = fakeSocketClient();
  const socket: SocketClient = {
    ...base,
    subscribe: ((channel: string, _accept: unknown, subscriber: { onEvent: (event: { data: ReceptionsChanged }) => void }) => {
      expect(channel).toBe(RECEPTIONS_CHANNEL);
      const listener = (data: ReceptionsChanged) => {
        subscriber.onEvent({ data });
      };
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    }) as SocketClient['subscribe'],
  };
  return {
    services: {
      api: {
        getReceptions: list,
        getReceptionFacets: () => Promise.resolve(FACETS),
        getReception: one,
        getReceptionProducts: productsOf,
      },
      socket,
    },
    list,
    one,
    products: productsOf,
    notify: (data) => {
      act(() => {
        for (const listener of listeners) listener(data);
      });
    },
    unsubscribed: () => listeners.size === 0,
    socket,
  };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: Harness, address = '/reception-history', language?: 'pt-BR') {
  const router = createMemoryRouter(
    [{ path: '/reception-history', element: <ReceptionHistoryPage services={h.services} /> }, { path: '*', element: <p>elsewhere</p> }],
    { initialEntries: [address] },
  );
  const view = render(
    <TestProviders language={language} socketClient={h.socket}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return { router, ...view };
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'Date'] });
  vi.setSystemTime(new Date(NOW));
});

afterEach(() => {
  vi.useRealTimers();
});

describe('the helpers of the view', () => {
  it('read the address, keep only what is valid and write back only what differs from the default', () => {
    const view = parseView(
      new URLSearchParams('page=3&size=50&satellite=goes-19&end=error&from=2026-11-01&to=2026-02-31&order=asc&x=1'),
    );
    expect(view).toEqual({
      ...DEFAULT_VIEW,
      page: 3,
      size: 50,
      satellite: 'goes-19',
      end: 'error',
      from: '2026-11-01',
      order: 'asc',
    });
    expect(parseView(new URLSearchParams('page=0&size=7&end=done'))).toEqual(DEFAULT_VIEW);
    expect(viewParams(DEFAULT_VIEW).toString()).toBe('');
    expect(viewParams(view).toString()).toBe('page=3&size=50&satellite=goes-19&end=error&from=2026-11-01&order=asc');
    expect(parseView(viewParams(view))).toEqual(view);
    expect(activeFilterCount(view)).toBe(3);
    expect(validDay('2026-02-29')).toBe(false);
    expect(validDay('2028-02-29')).toBe(true);
  });

  it('ask the server in UTC instants with the day after as the end of a range', () => {
    expect(apiQuery({ ...DEFAULT_VIEW, page: 2, from: '2026-11-01', to: '2026-11-30', end: 'in_progress' })).toEqual({
      limit: 25,
      offset: 25,
      order: 'desc',
      end: ['in_progress'],
      from: '2026-11-01T00:00:00Z',
      to: '2026-12-01T00:00:00Z',
    });
  });

  it('measure a duration to the end, to the checkpoint, to now, and say nothing when it is unknown', () => {
    const now = Date.parse(NOW);
    expect(durationMs(reception(1), now)).toBe(30 * 60_000);
    expect(durationMs(RUNNING, now)).toBe(Date.parse(NOW) - Date.parse(RUNNING.startedAt));
    expect(durationMs(NEVER_CHECKPOINTED, now)).toBeNull();
    expect(formatDuration(0)).toBe('0 s');
    expect(formatDuration(65_000)).toBe('1 min 5 s');
    expect(formatDuration(3_725_000)).toBe('1 h 2 min 5 s');
    expect(formatDuration(90_061_000)).toBe('1 d 1 h 1 min 1 s');
    expect(clockOffsetMs('2026-11-14T13:30:05.000Z', Date.parse(NOW))).toBe(5_000);
    expect(clockOffsetMs('not a time', 0)).toBe(0);
  });
});

describe('the guards', () => {
  it('accept the documented shapes and refuse a wrong field', () => {
    expect(isReceptionList(listOf([reception(1), RUNNING]))).toBe(true);
    expect(isReceptionList({ ...listOf([]), total: 'many' })).toBe(false);
    expect(isReceptionList(listOf([{ ...reception(1), endReason: 'finished' } as unknown as Reception]))).toBe(false);
    expect(isReceptionList(listOf([{ ...reception(1), statistics: { ...NO_STATISTICS, packetsLost: -1 } }]))).toBe(false);
    expect(isReceptionDetail({ reception: reception(1), now: NOW })).toBe(true);
    expect(isReceptionDetail({ reception: null, now: NOW })).toBe(false);
    expect(isReceptionFacets(FACETS)).toBe(true);
    expect(isReceptionFacets({ satellites: [1], pipelines: [] })).toBe(false);
    expect(isReceptionsChanged({ event: 'opened', id: 'r1' })).toBe(true);
    expect(isReceptionsChanged({ event: 'removed', id: 'r1' })).toBe(false);
  });
});

describe('the export', () => {
  it('addresses the server with the filters and the sort of the view and never with its page', () => {
    const view = { ...DEFAULT_VIEW, page: 3, size: 50, satellite: 'goes 19', end: 'error' as const, from: '2026-11-01', to: '2026-11-30', order: 'asc' as const };
    expect(exportUrl(view, 'csv')).toBe(
      '/api/v1/receptions/export?format=csv&order=asc&satellite=goes+19&end=error&from=2026-11-01T00%3A00%3A00Z&to=2026-12-01T00%3A00%3A00Z',
    );
    expect(exportUrl(DEFAULT_VIEW, 'json')).toBe('/api/v1/receptions/export?format=json&order=desc');
  });

  it('offers CSV and JSON for every match, not only the page, and says how many rows the file holds', async () => {
    const h = harness([reception(1), reception(2)], { total: 130 });
    await open(h, '/reception-history?page=2&size=25&satellite=goes-19');
    const group = screen.getByRole('group', { name: 'Export the receptions' });
    expect(within(group).getByText('Export 130 receptions as')).toBeInTheDocument();
    const csv = within(group).getByRole('link', { name: 'CSV' });
    const json = within(group).getByRole('link', { name: 'JSON' });
    expect(csv).toHaveAttribute('href', '/api/v1/receptions/export?format=csv&order=desc&satellite=goes-19');
    expect(csv).toHaveAttribute('download');
    expect(json).toHaveAttribute('href', '/api/v1/receptions/export?format=json&order=desc&satellite=goes-19');
    expect(within(group).queryByText(/stops there/)).not.toBeInTheDocument();
  });

  it('says that a history longer than the limit is cut, and counts the rows the file will hold', async () => {
    const h = harness([reception(1)], { total: EXPORT_ROW_LIMIT + 5 });
    await open(h);
    const group = screen.getByRole('group', { name: 'Export the receptions' });
    expect(within(group).getByText('Export 100,000 receptions as')).toBeInTheDocument();
    expect(within(group).getByText(/stops there/)).toBeInTheDocument();
  });

  it('is in Portuguese when the interface is', async () => {
    const h = harness([reception(1)], { total: 1 });
    await open(h, '/reception-history', 'pt-BR');
    expect(screen.getByRole('group', { name: 'Exportar as recepções' })).toBeInTheDocument();
    expect(screen.getByText('Exportar 1 recepção como')).toBeInTheDocument();
  });
});

describe('the table', () => {
  it('lists the receptions with real table semantics, the end badges as text and no invented value', async () => {
    const h = harness([RUNNING, INTERRUPTED, NEVER_CHECKPOINTED, reception(1)]);
    await open(h);
    const table = screen.getByRole('table', { name: 'Receptions' });
    const headers = within(table).getAllByRole('columnheader');
    expect(headers.map((header) => header.textContent)).toEqual([
      expect.stringContaining('Start (UTC)'),
      'End (UTC)',
      'Duration',
      'Satellite',
      'Pipeline',
      'How it ended',
      'Products',
    ]);
    expect(headers[0]).toHaveAttribute('aria-sort', 'descending');
    const rows = within(table).getAllByRole('row').slice(1);
    expect(rows).toHaveLength(4);
    // In progress: no end time, a duration up to now, and the playback mark.
    expect(within(rows[0] as HTMLElement).getAllByText('In progress').length).toBeGreaterThanOrEqual(2);
    expect(within(rows[0] as HTMLElement).getByText('Playback')).toBeInTheDocument();
    expect(within(rows[0] as HTMLElement).getByText('30 min 0 s')).toBeInTheDocument();
    // Interrupted: the end is the last checkpoint and says so.
    expect(within(rows[1] as HTMLElement).getByText('Interrupted')).toBeInTheDocument();
    expect(within(rows[1] as HTMLElement).getByText('last checkpoint')).toBeInTheDocument();
    // Interrupted before any checkpoint: the end and the duration are unavailable, never zero.
    expect(within(rows[2] as HTMLElement).getAllByRole('img', { name: /no value available/i }).length).toBe(2);
    // A normal end.
    expect(within(rows[3] as HTMLElement).getByText('Stopped')).toBeInTheDocument();
    expect(within(rows[3] as HTMLElement).getByText('30 min 0 s')).toBeInTheDocument();
    // The start of each row is the link to its detail and keeps the view.
    const link = within(rows[3] as HTMLElement).getByRole('link');
    expect(link).toHaveAttribute('href', '/reception-history?id=r1');
    expect(screen.getByText('4 receptions')).toBeInTheDocument();
  });

  it('updates the duration of a reception in progress while it runs', async () => {
    const h = harness([RUNNING]);
    await open(h);
    expect(screen.getByText('30 min 0 s')).toBeInTheDocument();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(5_000);
    });
    expect(screen.getByText('30 min 5 s')).toBeInTheDocument();
  });

  it('asks the server for the page, the filters and the sort, and keeps them in the address', async () => {
    const h = harness([reception(1)], { total: 120 });
    const { router } = await open(h, '/reception-history?page=2&size=25&satellite=goes-19&order=asc');
    expect(h.list).toHaveBeenLastCalledWith(
      { limit: 25, offset: 25, order: 'asc', satellite: ['goes-19'] },
      expect.anything(),
    );
    // Reverse the sort: back to the first page, newest first.
    fireEvent.click(screen.getByRole('button', { name: /Start \(UTC\)/ }));
    await settle();
    expect(router.state.location.search).toBe('?satellite=goes-19');
    // A filter starts again from the first page and is applied on the server.
    fireEvent.change(screen.getByLabelText('How it ended'), { target: { value: 'error' } });
    await settle();
    expect(router.state.location.search).toBe('?satellite=goes-19&end=error');
    expect(h.list).toHaveBeenLastCalledWith(
      { limit: 25, offset: 0, order: 'desc', satellite: ['goes-19'], end: ['error'] },
      expect.anything(),
    );
    fireEvent.change(screen.getByLabelText('From (UTC day)'), { target: { value: '2026-11-01' } });
    await settle();
    expect(router.state.location.search).toContain('from=2026-11-01');
    // The pager moves the page on the server.
    fireEvent.click(screen.getByRole('button', { name: 'Page 2' }));
    await settle();
    expect(router.state.location.search).toContain('page=2');
    expect(h.list).toHaveBeenLastCalledWith(expect.objectContaining({ offset: 25 }), expect.anything());
    // Clearing the filters removes them all.
    fireEvent.click(screen.getByRole('button', { name: 'Clear the filters' }));
    await settle();
    expect(router.state.location.search).toBe('');
  });

  it('offers the satellites and the pipelines of the history in the filters', async () => {
    await open(harness([reception(1)]));
    const satellite = screen.getByLabelText('Satellite');
    expect(within(satellite).getAllByRole('option').map((option) => option.textContent)).toEqual(['Any', 'goes-18', 'goes-19']);
    expect(within(screen.getByLabelText('How it ended')).getAllByRole('option')).toHaveLength(5);
  });

  it('says so when nothing is recorded, and when the filters match nothing', async () => {
    const empty = harness([]);
    await open(empty);
    expect(screen.getByText('No receptions recorded yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Go to the pipelines' })).toHaveAttribute('href', '/pipeline-manager');
    expect(screen.queryByRole('table')).not.toBeInTheDocument();
    document.body.innerHTML = '';
    const none = harness([]);
    await open(none, '/reception-history?satellite=goes-18');
    expect(screen.getByText('No reception matches the filters')).toBeInTheDocument();
    expect(screen.getAllByRole('button', { name: 'Clear the filters' })).toHaveLength(2);
  });

  it('shows the error with a retry and no stale table', async () => {
    const h = harness(new ApiClientError({ kind: 'api', code: 'api.internal_error', message: 'x', status: 500 }));
    await open(h);
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(h.list).toHaveBeenCalledTimes(2);
  });

  it('reloads on the notices of the channel, at most once a second, and unsubscribes when left', async () => {
    const h = harness([reception(1)]);
    const { unmount } = await open(h);
    expect(h.list).toHaveBeenCalledTimes(1);
    h.notify({ event: 'checkpointed', id: 'r1' });
    h.notify({ event: 'checkpointed', id: 'r1' });
    h.notify({ event: 'closed', id: 'r1' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(NOTICE_THROTTLE_MS + 10);
    });
    expect(h.list).toHaveBeenCalledTimes(2);
    unmount();
    expect(h.unsubscribed()).toBe(true);
  });

  it('is in Brazilian Portuguese when the language is', async () => {
    await open(harness([RUNNING, FAILED]), '/reception-history', 'pt-BR');
    expect(screen.getByRole('table', { name: 'Recepções' })).toBeInTheDocument();
    expect(screen.getAllByText('Em andamento').length).toBeGreaterThan(0);
    expect(within(screen.getByRole('table')).getByText('Erro')).toBeInTheDocument();
    expect(screen.getByText('Reprodução')).toBeInTheDocument();
    expect(screen.getByText('2 recepções')).toBeInTheDocument();
  });

  it('has no accessibility violation in either theme', async () => {
    const h = harness([RUNNING, INTERRUPTED, NEVER_CHECKPOINTED, FAILED]);
    vi.useRealTimers();
    await expectAccessibleInBothThemes(
      <TestProviders socketClient={h.socket}>
        <RouterProvider
          router={createMemoryRouter([{ path: '*', element: <ReceptionHistoryPage services={h.services} /> }], {
            initialEntries: ['/reception-history'],
          })}
        />
      </TestProviders>,
    );
  });
});

describe('the detail', () => {
  const address = '/reception-history?id=r1&satellite=goes-19&page=2';

  it('shows the configuration, the statistics as tiles and never turns an unavailable value into zero', async () => {
    const h = harness([], { detail: reception(1), products: [product(1), product(2)] });
    await open(h, address);
    expect(h.one).toHaveBeenCalledWith('r1', expect.anything());
    expect(screen.getByRole('heading', { level: 1, name: 'Reception of goes-19' })).toBeInTheDocument();
    const facts = document.querySelector('.reception-facts') as HTMLElement;
    expect(within(facts).getByText('RTL2838')).toBeInTheDocument();
    expect(within(facts).getByText('1,694.1')).toBeInTheDocument();
    expect(within(facts).getByText('Stopped')).toBeInTheDocument();
    expect(within(facts).getByText('version 2')).toBeInTheDocument();
    const tile = (label: string) => screen.getByText(label, { selector: '.stat-label' }).closest('.stat') as HTMLElement;
    expect(within(tile('Packets received')).getByText('120')).toBeInTheDocument();
    expect(within(tile('Packets lost')).getByText('0')).toBeInTheDocument();
    // Not provided by the pipeline: "—", not 0.
    expect(within(tile('Decoding errors')).queryByText('0')).not.toBeInTheDocument();
    expect(within(tile('Decoding errors')).getByRole('img', { name: /no value available/i })).toBeInTheDocument();
    expect(within(tile('Sample loss')).getByRole('img', { name: /no value available/i })).toBeInTheDocument();
    expect(within(tile('Signal quality, minimum')).getByText('5.5')).toBeInTheDocument();
    expect(within(tile('Signal quality, maximum')).getByText('8.5')).toBeInTheDocument();
    expect(screen.getByText('Indicator: modulation error ratio')).toBeInTheDocument();
    expect(within(tile('Duration')).getByText('30 min 0 s')).toBeInTheDocument();
    // The back link keeps the list the person came from.
    expect(screen.getByRole('link', { name: 'Back to the history' })).toHaveAttribute(
      'href',
      '/reception-history?satellite=goes-19&page=2',
    );
  });

  it('lists the products with their thumbnails, each a link to the viewer', async () => {
    const h = harness([], { detail: reception(1), products: [product(1), product(2)] });
    await open(h, address);
    expect(h.products).toHaveBeenCalledWith('r1', { limit: 12, offset: 0 }, expect.anything());
    const list = screen.getByRole('list', { name: 'Products of the reception' });
    const links = within(list).getAllByRole('link');
    expect(links).toHaveLength(2);
    expect(links[0]).toHaveAttribute('href', `/image-viewer?product=${product(1).id}`);
    expect(screen.getByText('2 products')).toBeInTheDocument();
  });

  it('names the predicted pass of a gated reception as an estimate, and none for another', async () => {
    const pass = { estimate: true as const, aos: '2026-11-14T10:01:00.000Z', los: '2026-11-14T10:12:00.000Z', maxElevationDeg: 47.25 };
    expect(isReceptionDetail({ reception: reception(1, { pass }), now: NOW })).toBe(true);
    expect(isReceptionDetail({ reception: reception(1, { pass: { ...pass, estimate: false } as unknown as typeof pass }), now: NOW })).toBe(false);
    await open(harness([], { detail: reception(1, { pass }) }), address);
    const facts = document.querySelector('.reception-facts') as HTMLElement;
    expect(within(facts).getByText('Predicted pass')).toBeInTheDocument();
    expect(within(facts).getByText(/estimate, maximum elevation 47.3°/)).toBeInTheDocument();
    document.body.innerHTML = '';
    await open(harness([], { detail: reception(1) }), address);
    expect(screen.queryByText('Predicted pass')).not.toBeInTheDocument();
  });

  it('offers the validation report of the reception as a download', async () => {
    await open(harness([], { detail: reception(1) }), address);
    const link = screen.getByRole('link', { name: 'Validation report' });
    expect(link).toHaveAttribute('href', '/api/v1/receptions/' + reception(1).id + '/validation-report');
    expect(link).toHaveAttribute('download');
  });

  it('says a reception with no product produced none', async () => {
    const h = harness([], { detail: reception(1, { productCount: 0 }), products: [] });
    await open(h, address);
    expect(screen.getByText('This reception produced no product.')).toBeInTheDocument();
  });

  it('explains an interrupted reception and a failed one', async () => {
    await open(harness([], { detail: INTERRUPTED }), '/reception-history?id=r2');
    expect(screen.getByText(/Its statistics are those of the last checkpoint/)).toBeInTheDocument();
    document.body.innerHTML = '';
    await open(harness([], { detail: FAILED }), '/reception-history?id=r1');
    expect(screen.getByText('The pipeline failed: pipeline.source_lost')).toBeInTheDocument();
  });

  it('follows a reception in progress: its duration runs and a notice about it reloads it', async () => {
    const h = harness([], { detail: RUNNING });
    await open(h, '/reception-history?id=r3');
    const tile = () => screen.getByText('Duration', { selector: '.stat-label' }).closest('.stat') as HTMLElement;
    expect(within(tile()).getByText('30 min 0 s')).toBeInTheDocument();
    await act(async () => {
      await vi.advanceTimersByTimeAsync(3_000);
    });
    expect(within(tile()).getByText('30 min 3 s')).toBeInTheDocument();
    // A notice about another reception does not reload this one.
    h.notify({ event: 'checkpointed', id: 'other' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(NOTICE_THROTTLE_MS + 10);
    });
    expect(h.one).toHaveBeenCalledTimes(1);
    h.notify({ event: 'closed', id: 'r3' });
    await act(async () => {
      await vi.advanceTimersByTimeAsync(NOTICE_THROTTLE_MS + 10);
    });
    expect(h.one).toHaveBeenCalledTimes(2);
  });

  it('says so when the reception is not in the history', async () => {
    const missing = new ApiClientError({ kind: 'api', code: 'reception.not_found', message: 'x', status: 404 });
    await open(harness([], { detail: missing }), '/reception-history?id=nope');
    expect(screen.getByText('This reception is not in the history')).toBeInTheDocument();
  });

  it('has no accessibility violation in either theme', async () => {
    const h = harness([], { detail: INTERRUPTED, products: [product(1)] });
    vi.useRealTimers();
    await expectAccessibleInBothThemes(
      <TestProviders socketClient={h.socket}>
        <RouterProvider
          router={createMemoryRouter([{ path: '*', element: <ReceptionHistoryPage services={h.services} /> }], {
            initialEntries: ['/reception-history?id=r2'],
          })}
        />
      </TestProviders>,
    );
  });
});
