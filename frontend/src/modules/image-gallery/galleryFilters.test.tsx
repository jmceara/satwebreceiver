// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { productQueryParams } from '../../api/client';
import { isProductFacets, isProductList } from '../../api/guards';
import type { ProductFacets, ProductItem, ProductList, ProductQuery } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { installMatchMedia, setNarrow } from '../../test/matchMedia';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { listingParams, viewerSearch } from '../image-viewer/listing';
import {
  apiFilters,
  DEFAULT_ORGANIZATION,
  galleryParams,
  listingSearch,
  ORGANIZATION_STORAGE_KEY,
  parseFilters,
  parseView,
  readOrganization,
  viewParams,
} from './galleryView';
import { ImageGalleryPage } from './ImageGalleryPage';
import { FILTER_DEBOUNCE_MS, type GalleryServices } from './useGallery';

// Synthetic fixtures of the shape of GET /api/v1/products and /facets (the backend contract test is
// crates/swr-api/tests/products.rs); no real station data.
function item(n: number, changes: Partial<ProductItem> = {}): ProductItem {
  return {
    id: n.toString(16).padStart(32, '0'),
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: `2026-11-14T12:${String(n % 60).padStart(2, '0')}:00.000Z`,
    timeFromReception: false,
    widthPx: 100,
    heightPx: 100,
    bitDepth: 16,
    reception: 'goes19',
    sizeBytes: 1_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    ...changes,
  };
}

const FACETS: ProductFacets = {
  satellite: { values: [{ value: 'goes-19', count: 7 }, { value: 'goes-18', count: 3 }], truncated: false },
  channel: { values: [{ value: 'C13', count: 6 }, { value: 'C02', count: 4 }], truncated: false },
  region: { values: [{ value: 'Full Disk', count: 8 }, { value: 'Mesoscale 1', count: 2 }], truncated: false },
  type: { values: [{ value: 'image-abi', count: 10 }], truncated: false },
  format: { values: [{ value: 'png', count: 9 }, { value: 'jpg', count: 1 }], truncated: false },
  status: { values: [{ value: 'complete', count: 9 }, { value: 'incomplete', count: 1 }], truncated: false },
  earliest: '2026-11-10T08:00:00.000Z',
  latest: '2026-11-14T12:59:00.000Z',
};

interface Harness {
  readonly services: GalleryServices;
  readonly load: ReturnType<typeof vi.fn<GalleryServices['api']['getProducts']>>;
  readonly facets: ReturnType<typeof vi.fn<GalleryServices['api']['getProductFacets']>>;
}

function harness(list: (query: ProductQuery) => ProductList): Harness {
  const load = vi.fn<GalleryServices['api']['getProducts']>((query) => Promise.resolve(list(query)));
  const facets = vi.fn<GalleryServices['api']['getProductFacets']>(() => Promise.resolve(FACETS));
  return { services: { api: { getProducts: load, getProductFacets: facets }, socket: fakeSocketClient() }, load, facets };
}

const some = (query: ProductQuery): ProductList => ({
  items: Array.from({ length: 3 }, (_, index) => item(30 - index)),
  total: 40,
  offset: query.offset,
  limit: query.limit,
  nextCursor: null,
});

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

/** Lets the wait that follows a change of the filters pass. */
const debounce = () =>
  act(async () => {
    await new Promise((resolve) => {
      setTimeout(resolve, FILTER_DEBOUNCE_MS + 30);
    });
  });

async function open(h: Harness, address = '/image-gallery', language?: 'pt-BR') {
  const router = createMemoryRouter(
    [{ path: '/image-gallery', element: <ImageGalleryPage services={h.services} /> }, { path: '*', element: <p>elsewhere</p> }],
    { initialEntries: [address] },
  );
  const view = render(
    <TestProviders language={language} socketClient={h.services.socket as ReturnType<typeof fakeSocketClient>}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return { router, ...view };
}

const lastQuery = (h: Harness): ProductQuery => h.load.mock.calls[h.load.mock.calls.length - 1]?.[0] as ProductQuery;

beforeEach(() => {
  window.localStorage.clear();
  installMatchMedia(false);
});

describe('the address of the gallery view', () => {
  it('reads the filters, the sort, the grouping, the page and the size, and writes them back as they were', () => {
    const address =
      'page=3&size=48&satellite=goes-19&satellite=goes-18&channel=C13&status=complete&from=2026-11-10&to=2026-11-12&timeFrom=06:00&timeTo=18:30&sort=channel&order=desc&group=date';
    const view = parseView(new URLSearchParams(address), DEFAULT_ORGANIZATION);
    expect(view.page).toBe(3);
    expect(view.size).toBe(48);
    expect(view.filters.satellite).toEqual(['goes-19', 'goes-18']);
    expect(view.filters.status).toEqual(['complete']);
    expect([view.sort, view.order, view.group]).toEqual(['channel', 'desc', 'date']);
    expect(viewParams(view, true).toString()).toBe(new URLSearchParams(address).toString());
  });

  it('drops what is not valid and keeps the start of a reversed range', () => {
    const filters = parseFilters(
      new URLSearchParams(
        'status=done&status=incomplete&from=2026-02-30&to=2026-11-12&timeFrom=18:00&timeTo=06:00&channel=&satellite=a%00b&region=ok',
      ),
    );
    expect(filters.status).toEqual(['incomplete']);
    expect(filters.from).toBeNull();
    expect(filters.to).toBe('2026-11-12');
    expect([filters.timeFrom, filters.timeTo]).toEqual(['18:00', null]);
    expect(filters.channel).toEqual([]);
    expect(filters.satellite).toEqual([]);
    expect(filters.region).toEqual(['ok']);
    const many = new URLSearchParams(Array.from({ length: 30 }, (_, n) => `channel=C${String(n)}`).join('&'));
    expect(parseFilters(many).channel).toHaveLength(20);
  });

  it('says the same in the words of the API, with the days as UTC instants and the last day included', () => {
    const filters = parseFilters(new URLSearchParams('from=2026-11-14&to=2026-11-30&timeFrom=06:00&channel=C13&channel=C02'));
    expect(apiFilters(filters)).toEqual({
      channel: ['C13', 'C02'],
      from: '2026-11-14T00:00:00Z',
      to: '2026-12-01T00:00:00Z',
      timeFrom: '06:00',
    });
    expect(productQueryParams({ ...apiFilters(filters), media: 'image' }).toString()).toBe(
      'media=image&channel=C13&channel=C02&from=2026-11-14T00%3A00%3A00Z&to=2026-12-01T00%3A00%3A00Z&timeFrom=06%3A00',
    );
  });

  it('writes the organization only when it is not the default, or when it was written before', () => {
    const plain = parseView(new URLSearchParams('page=1&size=24'), DEFAULT_ORGANIZATION);
    expect(viewParams(plain, false).toString()).toBe('page=1&size=24');
    expect(viewParams(plain, true).toString()).toBe('page=1&size=24&sort=time&order=desc&group=none');
    const grouped = { ...plain, group: 'channel' as const };
    expect(viewParams(grouped, false).toString()).toBe('page=1&size=24&sort=time&order=desc&group=channel');
  });

  it('takes the remembered organization only when the address has none', () => {
    const remembered = { sort: 'satellite' as const, order: 'asc' as const, group: 'channel' as const };
    expect(parseView(new URLSearchParams('page=1'), remembered).group).toBe('channel');
    expect(parseView(new URLSearchParams('page=1&sort=time&order=desc&group=none'), remembered)).toMatchObject({
      sort: 'time',
      order: 'desc',
      group: null,
    });
    expect(parseView(new URLSearchParams('sort=bogus&group=bogus'), remembered)).toMatchObject({ sort: 'time', order: 'desc', group: null });
  });

  it('is handed to the viewer: its listing is the filters and the organization, never the page', () => {
    const view = parseView(
      new URLSearchParams('page=2&size=24&channel=C13&status=complete&from=2026-11-14&timeFrom=06:00&sort=satellite&group=date'),
      DEFAULT_ORGANIZATION,
    );
    const listing = listingSearch(view);
    expect(listing.toString()).toBe('channel=C13&status=complete&from=2026-11-14&timeFrom=06%3A00&sort=satellite&order=asc&group=date');
    const viewer = new URLSearchParams(`product=${'1'.padStart(32, '0')}&page=2&size=24&${listing.toString()}`);
    expect(listingParams(viewer).toString()).toBe(
      'media=image&channel=C13&status=complete&from=2026-11-14T00%3A00%3A00Z&timeFrom=06%3A00&sort=satellite&order=asc&group=date',
    );
    // The way back leads to the same view of the gallery.
    expect(galleryParams(viewer).toString()).toBe(
      'page=2&size=24&channel=C13&status=complete&from=2026-11-14&timeFrom=06%3A00&sort=satellite&order=asc&group=date',
    );
    // Another image of the listing keeps all of it.
    expect(viewerSearch(viewer, '2'.padStart(32, '0'), 30)).toContain('channel=C13');
  });

  it('remembers the last organization in the browser, and nothing else about the view', () => {
    expect(readOrganization()).toEqual(DEFAULT_ORGANIZATION);
    window.localStorage.setItem(ORGANIZATION_STORAGE_KEY, JSON.stringify({ sort: 'region', order: 'asc', group: 'status', channel: ['C13'] }));
    expect(readOrganization()).toEqual({ sort: 'region', order: 'asc', group: 'status' });
    window.localStorage.setItem(ORGANIZATION_STORAGE_KEY, '{broken');
    expect(readOrganization()).toEqual(DEFAULT_ORGANIZATION);
    window.localStorage.setItem(ORGANIZATION_STORAGE_KEY, JSON.stringify({ sort: 'bogus', group: 7 }));
    expect(readOrganization()).toEqual(DEFAULT_ORGANIZATION);
  });
});

describe('the contract guards', () => {
  it('accept the facets and the groups and refuse a wrong field', () => {
    expect(isProductFacets(FACETS)).toBe(true);
    expect(isProductFacets({ ...FACETS, channel: { values: [{ value: 'C13', count: 'many' }], truncated: false } })).toBe(false);
    expect(isProductFacets({ ...FACETS, earliest: 5 })).toBe(false);
    const list = { ...some({ media: 'image', limit: 24, offset: 0 }) };
    expect(isProductList({ ...list, groups: { by: 'channel', truncated: false, items: [{ value: null, count: 2 }] } })).toBe(true);
    expect(isProductList({ ...list, groups: { by: 'path', truncated: false, items: [] } })).toBe(false);
    expect(isProductList({ ...list, groups: { by: 'channel', truncated: false, items: [{ value: 3, count: 2 }] } })).toBe(false);
  });
});

describe('the filter bar', () => {
  it('offers the values and counts the index gives, never a list of its own', async () => {
    const h = harness(some);
    await open(h);
    expect(h.facets).toHaveBeenCalledWith({ media: 'image' }, expect.anything());
    const satellite = within(screen.getByRole('group', { name: 'Satellite' }));
    expect(satellite.getByRole('checkbox', { name: /goes-19/ })).not.toBeChecked();
    expect(within(satellite.getByRole('checkbox', { name: /goes-19/ }).closest('label') as HTMLElement).getByText('7')).toBeInTheDocument();
    // The status vocabulary is translated through the catalog.
    expect(within(screen.getByRole('group', { name: 'Reception status' })).getByRole('checkbox', { name: /Incomplete/ })).toBeInTheDocument();
    expect(screen.getByLabelText('From date (UTC)')).toHaveAttribute('min', '2026-11-10');
    expect(screen.getByLabelText('From date (UTC)')).toHaveAttribute('max', '2026-11-14');
    expect(screen.getByLabelText('From time of day (UTC)')).toHaveAttribute('type', 'time');
  });

  it.each([
    ['satellite', 'Satellite', /goes-18/, 'satellite=goes-18', { satellite: ['goes-18'] }],
    ['channel', 'Channel', /C02/, 'channel=C02', { channel: ['C02'] }],
    ['region', 'Region', /Mesoscale 1/, 'region=Mesoscale+1', { region: ['Mesoscale 1'] }],
    ['type', 'Product type', /image-abi/, 'type=image-abi', { type: ['image-abi'] }],
    ['format', 'Format', /jpg/, 'format=jpg', { format: ['jpg'] }],
    ['status', 'Reception status', /Incomplete/, 'status=incomplete', { status: ['incomplete'] }],
  ])('filters by %s alone, on the server, through the address', async (_key, group, option, search, expected) => {
    const h = harness(some);
    const { router } = await open(h);
    fireEvent.click(within(screen.getByRole('group', { name: group })).getByRole('checkbox', { name: option }));
    expect(router.state.location.search).toBe(`?page=1&size=24&${search}`);
    await debounce();
    expect(lastQuery(h)).toEqual({ media: 'image', limit: 24, offset: 0, ...expected });
    expect(h.facets).toHaveBeenLastCalledWith({ media: 'image', ...expected }, expect.anything());
    // The chip names it and removes it.
    const chips = screen.getByRole('list', { name: 'Active filters' });
    fireEvent.click(within(chips).getByRole('button', { name: /^Remove filter/ }));
    expect(router.state.location.search).toBe('?page=1&size=24');
    await debounce();
    expect(lastQuery(h)).toEqual({ media: 'image', limit: 24, offset: 0 });
  });

  it('filters by a day range and a time-of-day range, both in UTC', async () => {
    const h = harness(some);
    const { router } = await open(h);
    fireEvent.change(screen.getByLabelText('From date (UTC)'), { target: { value: '2026-11-12' } });
    fireEvent.change(screen.getByLabelText('To date (UTC)'), { target: { value: '2026-11-13' } });
    fireEvent.change(screen.getByLabelText('From time of day (UTC)'), { target: { value: '06:00' } });
    fireEvent.change(screen.getByLabelText('To time of day (UTC)'), { target: { value: '18:30' } });
    expect(router.state.location.search).toBe('?page=1&size=24&from=2026-11-12&to=2026-11-13&timeFrom=06%3A00&timeTo=18%3A30');
    await debounce();
    expect(lastQuery(h)).toEqual({
      media: 'image',
      limit: 24,
      offset: 0,
      from: '2026-11-12T00:00:00Z',
      to: '2026-11-14T00:00:00Z',
      timeFrom: '06:00',
      timeTo: '18:30',
    });
    const chips = within(screen.getByRole('list', { name: 'Active filters' }));
    expect(chips.getByText('From 2026-11-12 UTC')).toBeInTheDocument();
    expect(chips.getByText('Until 2026-11-13 UTC')).toBeInTheDocument();
    expect(chips.getByText('From 06:00 UTC each day')).toBeInTheDocument();
    fireEvent.click(chips.getByRole('button', { name: 'Remove filter Until 2026-11-13 UTC' }));
    expect(router.state.location.search).not.toContain('to=');
  });

  it('combines criteria, takes several values of one, and clears everything at once', async () => {
    const h = harness(some);
    const { router } = await open(h, '/image-gallery?page=3&size=24');
    fireEvent.click(within(screen.getByRole('group', { name: 'Channel' })).getByRole('checkbox', { name: /C13/ }));
    fireEvent.click(within(screen.getByRole('group', { name: 'Channel' })).getByRole('checkbox', { name: /C02/ }));
    fireEvent.click(within(screen.getByRole('group', { name: 'Reception status' })).getByRole('checkbox', { name: /Complete/ }));
    // A change of the filters goes back to the first page.
    expect(router.state.location.search).toBe('?page=1&size=24&channel=C13&channel=C02&status=complete');
    await debounce();
    expect(lastQuery(h)).toMatchObject({ channel: ['C13', 'C02'], status: ['complete'], offset: 0 });
    expect(within(screen.getByRole('list', { name: 'Active filters' })).getAllByRole('listitem')).toHaveLength(4);
    expect(screen.getByText('40 images match the filters')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Clear all' }));
    expect(router.state.location.search).toBe('?page=1&size=24');
    expect(screen.queryByRole('list', { name: 'Active filters' })).not.toBeInTheDocument();
  });

  it('waits for the next change before asking again, and cancels the request still running', async () => {
    vi.useFakeTimers();
    try {
      const h = harness(some);
      const signals: AbortSignal[] = [];
      h.load.mockImplementation((query, options) => {
        if (options?.signal !== undefined) signals.push(options.signal);
        return Promise.resolve(some(query));
      });
      const router = createMemoryRouter([{ path: '/image-gallery', element: <ImageGalleryPage services={h.services} /> }], {
        initialEntries: ['/image-gallery'],
      });
      render(
        <TestProviders>
          <RouterProvider router={router} />
        </TestProviders>,
      );
      await act(async () => {
        await vi.advanceTimersByTimeAsync(10);
      });
      expect(h.load).toHaveBeenCalledTimes(1);
      const boxes = () => within(screen.getByRole('group', { name: 'Channel' }));
      fireEvent.click(boxes().getByRole('checkbox', { name: /C13/ }));
      fireEvent.click(boxes().getByRole('checkbox', { name: /C02/ }));
      await act(async () => {
        await vi.advanceTimersByTimeAsync(FILTER_DEBOUNCE_MS - 50);
      });
      expect(h.load).toHaveBeenCalledTimes(1);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(100);
      });
      // One request for both changes; the first one was superseded and cancelled.
      expect(h.load).toHaveBeenCalledTimes(2);
      expect(signals[0]?.aborted).toBe(true);
      expect(lastQuery(h)).toMatchObject({ channel: ['C13', 'C02'] });
    } finally {
      vi.useRealTimers();
    }
  });

  it('is operated with the keyboard: the boxes, the dates and the chips are reached and used', async () => {
    const user = userEvent.setup();
    const h = harness(some);
    const { router } = await open(h);
    // The criteria are native disclosures: the summary is reached by Tab, the boxes inside are boxes.
    const box = within(screen.getByRole('group', { name: 'Satellite' })).getByRole('checkbox', { name: /goes-18/ });
    box.focus();
    expect(box).toHaveFocus();
    await user.keyboard(' ');
    expect(box).toBeChecked();
    expect(router.state.location.search).toContain('satellite=goes-18');
    const remove = screen.getByRole('button', { name: 'Remove filter Satellite: goes-18' });
    remove.focus();
    await user.keyboard('{Enter}');
    expect(router.state.location.search).not.toContain('satellite');
    // Every control has a label.
    for (const control of screen.getAllByRole('checkbox')) expect(control).toHaveAccessibleName();
    expect(screen.getByLabelText('From date (UTC)')).toBeInTheDocument();
  });

  it('keeps a chosen value the index no longer offers, with a count of zero', async () => {
    const h = harness(some);
    await open(h, '/image-gallery?channel=C99');
    const box = within(screen.getByRole('group', { name: 'Channel' })).getByRole('checkbox', { name: /C99/ });
    expect(box).toBeChecked();
    expect(within(box.closest('label') as HTMLElement).getByText('0')).toBeInTheDocument();
  });

  it('collapses into a panel below 880 px, opened by a button that shows the number of active filters', async () => {
    installMatchMedia(true, 700);
    const h = harness(some);
    await open(h, '/image-gallery?channel=C13&status=complete');
    const button = screen.getByRole('button', { name: 'Filters (2)' });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    const panel = document.getElementById(button.getAttribute('aria-controls') as string) as HTMLElement;
    expect(panel).toHaveAttribute('hidden');
    // The chips stay in sight.
    expect(screen.getByRole('list', { name: 'Active filters' })).toBeVisible();
    fireEvent.click(button);
    expect(button).toHaveAttribute('aria-expanded', 'true');
    expect(panel).not.toHaveAttribute('hidden');
    setNarrow(false);
    expect(screen.queryByRole('button', { name: /^Filters/ })).not.toBeInTheDocument();
    expect(panel).not.toHaveAttribute('hidden');
  });

  it('opens the criteria in a modal dialog below 560 px, keeping the chips in sight (task 225)', async () => {
    installMatchMedia(true, 360);
    const h = harness(some);
    await open(h, '/image-gallery?channel=C13&status=complete');
    const button = screen.getByRole('button', { name: 'Filters (2)' });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.queryByRole('group', { name: 'Channel' })).not.toBeInTheDocument();
    fireEvent.click(button);
    const dialog = screen.getByRole('dialog', { name: 'Filters' });
    expect(within(dialog).getByRole('group', { name: 'Channel' })).toBeInTheDocument();
    fireEvent.click(within(dialog).getAllByRole('button', { name: 'Close' })[1] as HTMLElement);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Active filters' })).toBeVisible();
  });

  it('says so when the values to filter by cannot be loaded, and the chosen filters still apply', async () => {
    const h = harness(some);
    h.facets.mockRejectedValue(new Error('down'));
    await open(h, '/image-gallery?channel=C13');
    expect(screen.getByText(/could not be loaded/)).toBeInTheDocument();
    expect(within(screen.getByRole('group', { name: 'Channel' })).getByRole('checkbox', { name: /C13/ })).toBeChecked();
  });
});

describe('sort and grouping', () => {
  afterEach(() => {
    window.localStorage.clear();
  });

  it('sorts on the server, remembers the choice, and goes back to the first page', async () => {
    const h = harness(some);
    const { router, unmount } = await open(h, '/image-gallery?page=2&size=24');
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'satellite' } });
    expect(router.state.location.search).toBe('?page=1&size=24&sort=satellite&order=asc&group=none');
    await settle();
    expect(lastQuery(h)).toEqual({ media: 'image', limit: 24, offset: 0, sort: 'satellite' });
    fireEvent.change(screen.getByLabelText('Order'), { target: { value: 'desc' } });
    await settle();
    expect(lastQuery(h)).toEqual({ media: 'image', limit: 24, offset: 0, sort: 'satellite', order: 'desc' });
    expect(JSON.parse(window.localStorage.getItem(ORGANIZATION_STORAGE_KEY) ?? 'null')).toEqual({ sort: 'satellite', order: 'desc', group: null });
    unmount();
    // The next visit starts with it; the filters are not remembered.
    const again = harness(some);
    await open(again, '/image-gallery?channel=C13&page=1');
    expect(lastQuery(again)).toMatchObject({ sort: 'satellite', order: 'desc', channel: ['C13'] });
    unmount();
    const fresh = harness(some);
    await open(fresh, '/image-gallery');
    expect(lastQuery(fresh)).toEqual({ media: 'image', limit: 24, offset: 0, sort: 'satellite', order: 'desc' });
    expect(lastQuery(fresh).channel).toBeUndefined();
  });

  it('labels the order of the date as newest and oldest first, and the others as ascending and descending', async () => {
    const h = harness(some);
    await open(h);
    const order = screen.getByLabelText('Order');
    expect(within(order).getByRole('option', { name: 'Newest first' })).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Sort by'), { target: { value: 'channel' } });
    expect(within(screen.getByLabelText('Order')).getByRole('option', { name: 'Ascending' })).toBeInTheDocument();
  });

  it('groups on the server and shows a header with the value and the count of each group', async () => {
    const h = harness((query) => ({
      items: [item(5, { channel: 'C13' }), item(4, { channel: 'C13' }), item(3, { channel: 'C02' }), item(2, { channel: null })],
      total: 12,
      offset: query.offset,
      limit: query.limit,
      nextCursor: null,
      groups: {
        by: 'channel',
        truncated: false,
        items: [
          { value: 'C13', count: 6 },
          { value: 'C02', count: 5 },
          { value: null, count: 1 },
        ],
      },
    }));
    const { router } = await open(h);
    fireEvent.change(screen.getByLabelText('Group by'), { target: { value: 'channel' } });
    expect(router.state.location.search).toBe('?page=1&size=24&sort=time&order=desc&group=channel');
    await settle();
    expect(lastQuery(h)).toEqual({ media: 'image', limit: 24, offset: 0, group: 'channel' });
    const headings = screen.getAllByRole('heading', { level: 2 });
    expect(headings.map((heading) => heading.textContent)).toEqual(['Channel C136 images', 'Channel C025 images', 'Unknown1 images']);
    // Each group is a list named by its header.
    const first = screen.getByRole('list', { name: /Channel C13/ });
    expect(within(first).getAllByRole('listitem')).toHaveLength(2);
    // Paging stays server-side: the pager is there for the 12 images.
    expect(screen.queryByRole('navigation', { name: 'Pagination' })).not.toBeInTheDocument();
  });

  it('groups by date with the UTC day and by status with the translated name', async () => {
    const h = harness((query) => ({
      items: [item(5), item(4, { status: 'incomplete', time: '2026-11-13T09:00:00.000Z' })],
      total: 2,
      offset: query.offset,
      limit: query.limit,
      nextCursor: null,
      groups: { by: 'date', truncated: false, items: [{ value: '2026-11-14', count: 1 }, { value: '2026-11-13', count: 1 }] },
    }));
    await open(h, '/image-gallery?group=date&sort=time&order=desc');
    expect(screen.getAllByRole('heading', { level: 2 }).map((heading) => heading.textContent)).toEqual([
      '2026-11-14 UTC1 images',
      '2026-11-13 UTC1 images',
    ]);
  });

  it('keeps the filters, the sort and the grouping in the link to the viewer', async () => {
    const h = harness(some);
    await open(h, '/image-gallery?page=2&size=24&channel=C13&sort=satellite&order=asc&group=date');
    const link = screen.getAllByRole('link')[0] as HTMLAnchorElement;
    expect(link.getAttribute('href')).toBe(
      `/image-viewer?product=${'1e'.padStart(32, '0')}&page=2&size=24&channel=C13&sort=satellite&order=asc&group=date`,
    );
  });
});

describe('the two empty states', () => {
  it('says no image matches the filters, offers to clear them, and keeps the bar', async () => {
    const h = harness((query) => ({ items: [], total: 0, offset: query.offset, limit: query.limit, nextCursor: null }));
    const { router } = await open(h, '/image-gallery?channel=C99');
    expect(screen.getByText('No images match the filters')).toBeInTheDocument();
    expect(screen.queryByText('No images received yet')).not.toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Channel' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Clear all filters' }));
    expect(router.state.location.search).toBe('?page=1&size=24');
  });

  it('says no image was received when there are none and no filter, with no bar to filter by', async () => {
    const h = harness((query) => ({ items: [], total: 0, offset: query.offset, limit: query.limit, nextCursor: null }));
    await open(h);
    expect(screen.getByText('No images received yet')).toBeInTheDocument();
    expect(screen.queryByText('No images match the filters')).not.toBeInTheDocument();
    expect(screen.queryByRole('region', { name: 'Filters' })).not.toBeInTheDocument();
  });
});

describe('the language and the accessibility of the filters', () => {
  it('has the same texts in Brazilian Portuguese', async () => {
    const h = harness(some);
    await open(h, '/image-gallery?channel=C13', 'pt-BR');
    expect(screen.getByRole('region', { name: 'Filtros' })).toBeInTheDocument();
    expect(screen.getByLabelText('Da data (UTC)')).toBeInTheDocument();
    expect(screen.getByLabelText('Ordenar por')).toBeInTheDocument();
    expect(screen.getByText('Canal: C13')).toBeInTheDocument();
    expect(screen.getByText('40 imagens correspondem aos filtros')).toBeInTheDocument();
    const en = CATALOGS['en'] as unknown as Record<string, Record<string, unknown>>;
    const pt = CATALOGS['pt-BR'] as unknown as Record<string, Record<string, unknown>>;
    const same = (a: Record<string, unknown>, b: Record<string, unknown>) => {
      expect(Object.keys(b).sort()).toEqual(Object.keys(a).sort());
      for (const key of Object.keys(a)) {
        const left = a[key];
        const right = b[key];
        if (typeof left === 'object' && left !== null) same(left as Record<string, unknown>, right as Record<string, unknown>);
      }
    };
    same(en['gallery'] ?? {}, pt['gallery'] ?? {});
  });

  it('has no accessibility violation in either theme, with filters, chips and groups', async () => {
    const h = harness((query) => ({
      ...some(query),
      groups: { by: 'channel', truncated: false, items: [{ value: 'C13', count: 40 }] },
    }));
    const router = createMemoryRouter([{ path: '/image-gallery', element: <ImageGalleryPage services={h.services} /> }], {
      initialEntries: ['/image-gallery?channel=C13&from=2026-11-12&group=channel&sort=time&order=desc'],
    });
    await expectAccessibleInBothThemes(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
  });
});
