// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../api/errors';
import type { PublicGallery, PublicProduct, PublicSearchNode, PublicSearchRequest, PublicSearchResult } from '../api/publicGallery';
import { I18nProvider } from '../i18n/I18nProvider';
import { accessibilityViolations } from '../test/axe';
import { PublicGalleryApp, type PublicGalleryClient } from './PublicGalleryApp';
import { encodeFilter } from './searchTree';

const NOW = Date.parse('2026-11-23T15:00:00Z');

const GALLERY: PublicGallery = {
  title: 'Sky over the station',
  maxAgeDays: 7,
  products: [
    { selector: 'rule:false-colour-fc', kind: 'rule', value: 'false-colour-fc', name: 'False colour (FC)' },
    { selector: 'channel:13', kind: 'channel', value: '13' },
    { selector: 'animation:fc-anim', kind: 'animation', value: 'fc-anim', name: 'False colour (FC)' },
  ],
  station: null,
  search: {
    fields: [
      { field: 'kind', operators: ['eq', 'in'], values: ['image', 'animation'] },
      { field: 'product', operators: ['eq', 'in'] },
      { field: 'satellite', operators: ['eq', 'in'] },
      { field: 'channel', operators: ['eq', 'in'] },
      { field: 'region', operators: ['eq', 'in'] },
      { field: 'rule', operators: ['eq', 'in'] },
      { field: 'time', operators: ['between'] },
      { field: 'title', operators: ['contains'] },
    ],
    limits: {
      maxDepth: 3,
      maxConditions: 12,
      maxInValues: 20,
      maxPageSize: 60,
      defaultPageSize: 24,
      maxResults: 1000,
      minContainsChars: 2,
      maxValueBytes: 128,
      maxBodyBytes: 8192,
    },
  },
};

function product(id: string, minutesAgo: number, overrides: Partial<PublicProduct> = {}): PublicProduct {
  return {
    id,
    product: 'rule:false-colour-fc',
    satellite: 'goes-19',
    channel: '13',
    region: 'Full Disk',
    rule: 'false-colour-fc',
    title: null,
    status: 'complete',
    time: new Date(NOW - minutesAgo * 60_000).toISOString(),
    widthPx: 5424,
    heightPx: 5424,
    ...overrides,
  };
}

const FC = product('a'.repeat(32), 10);
const IR = product('b'.repeat(32), 20, { product: 'channel:13', rule: null });
const ANIM = product('c'.repeat(32), 30, { product: 'animation:fc-anim', kind: 'animation', format: 'gif', frameCount: 12, durationMs: 2400, sizeBytes: 1_500_000 });

function answer(items: readonly PublicProduct[], nextPage: number | null = null): PublicSearchResult {
  return { items, total: items.length, page: 1, pageSize: 24, nextPage };
}

function client(search: PublicGalleryClient['searchPublicGallery']): PublicGalleryClient {
  return {
    getPublicGallery: vi.fn(() => Promise.resolve(GALLERY)),
    getPublicLatest: vi.fn(() => Promise.resolve({ items: [FC, IR] })),
    getPublicProducts: vi.fn(() => Promise.resolve({ items: [FC, IR], total: 2, nextCursor: null })),
    searchPublicGallery: search,
    getPublicTilesManifest: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicOverlay: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicPixel: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicValues: vi.fn(() => Promise.resolve({})),
  };
}

function renderPage(api: PublicGalleryClient) {
  return render(
    <I18nProvider initialLanguage="en">
      <PublicGalleryApp api={api} fetcher={vi.fn(() => Promise.resolve(new Response(new Blob(), { status: 503 })))} now={() => NOW} />
    </I18nProvider>,
  );
}

const lastRequest = (api: PublicGalleryClient): PublicSearchRequest | undefined =>
  vi.mocked(api.searchPublicGallery).mock.lastCall?.[0];

/** The period of the page (the shortest that holds the newest image: one day) is always one of the conditions. */
const periodOf = (days: number) => ({ field: 'time', operator: 'between', value: [new Date(NOW - days * 86_400_000).toISOString(), null] });
const period = periodOf(1);

beforeEach(() => {
  window.history.replaceState(null, '', '/public');
});
afterEach(() => {
  cleanup();
  window.history.replaceState(null, '', '/');
});

describe('the search of the public gallery', () => {
  it('uses the plain list until the visitor searches', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([]))));
    renderPage(api);
    await screen.findByText('2 images');
    expect(api.searchPublicGallery).not.toHaveBeenCalled();
    expect(screen.getByRole('searchbox', { name: 'Search the gallery' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Filters' })).toHaveAttribute('aria-expanded', 'false');
  });

  it('searches the titles, shows images and animations, and keeps the search in the address', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([FC, ANIM]))));
    renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    await user.type(screen.getByRole('searchbox', { name: 'Search the gallery' }), 'cloud{Enter}');
    await waitFor(() => {
      expect(lastRequest(api)).toBeDefined();
    });
    expect(lastRequest(api)).toEqual({
      filter: { op: 'and', children: [{ field: 'title', operator: 'contains', value: 'cloud' }, period] },
      sort: 'newest',
      page: 1,
      pageSize: 24,
    });
    // The image is a tile, the animation a card that plays in the page.
    expect(await screen.findAllByRole('button', { name: /^Open False colour \(FC\), / })).not.toHaveLength(0);
    expect(screen.getByRole('button', { name: /^Play the animation of False colour \(FC\) \(animation\)/ })).toBeInTheDocument();
    expect(screen.getByText('Showing: Title contains cloud')).toBeInTheDocument();
    expect(new URLSearchParams(window.location.search).get('q')).toBe('cloud');
    // Clearing goes back to the plain list and the plain address.
    await user.click(screen.getByRole('button', { name: 'Clear all' }));
    await waitFor(() => {
      expect(window.location.search).toBe('');
    });
    expect(screen.queryByText(/^Showing:/)).toBeNull();
  });

  it('refuses a text under two characters without asking the server', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([]))));
    renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    await user.type(screen.getByRole('searchbox', { name: 'Search the gallery' }), 'a{Enter}');
    expect(await screen.findByRole('alert')).toHaveTextContent('Type at least 2 characters');
    expect(api.searchPublicGallery).not.toHaveBeenCalled();
  });

  it('builds a nested filter, combines it with the chips and the period, and puts it in the address', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([IR]))));
    const { container } = renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Filters' }));
    const builder = container.querySelector<HTMLElement>('.pg-builder');
    if (builder === null) throw new Error('the builder is not there');
    const panel = within(builder);
    expect(panel.getByText('No conditions yet. Add one to narrow the gallery.')).toBeInTheDocument();

    await user.click(panel.getByRole('button', { name: 'Add condition' }));
    await user.selectOptions(panel.getByRole('combobox', { name: 'Field' }), 'Channel');
    await user.type(panel.getByRole('textbox', { name: 'Value' }), '13');
    await user.click(panel.getByRole('button', { name: 'Add group' }));
    const groups = panel.getAllByRole('group');
    const inner = groups[1];
    if (inner === undefined) throw new Error('the group is not there');
    await user.click(within(inner).getByRole('button', { name: 'Add condition' }));
    await user.selectOptions(within(inner).getByRole('combobox', { name: 'Field' }), 'Region');
    await user.type(within(inner).getByRole('textbox', { name: 'Value' }), 'Full Disk');
    await user.click(within(inner).getByRole('button', { name: 'Add condition' }));
    const second = within(inner).getAllByRole('combobox', { name: 'Field' }).at(-1);
    if (second === undefined) throw new Error('the second condition is not there');
    await user.selectOptions(second, 'Region');
    const third = within(inner).getAllByRole('textbox', { name: 'Value' }).at(-1);
    if (third === undefined) throw new Error('the second value is not there');
    await user.type(third, 'Americas');
    // The new group is an OR by default: the match of the root stays AND.
    await user.click(panel.getByRole('button', { name: 'Apply filters' }));

    await waitFor(() => {
      expect(lastRequest(api)).toBeDefined();
    });
    const filter = lastRequest(api)?.filter as PublicSearchNode;
    expect(filter).toEqual({
      op: 'and',
      children: [
        period,
        { field: 'channel', operator: 'eq', value: '13' },
        {
          op: 'or',
          children: [
            { field: 'region', operator: 'eq', value: 'Full Disk' },
            { field: 'region', operator: 'eq', value: 'Americas' },
          ],
        },
      ],
    });
    expect(screen.getByText('Showing: Channel is 13 and (Region is Full Disk or Region is Americas)')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Filters (3)' })).toBeInTheDocument();
    expect(new URLSearchParams(window.location.search).get('f')).not.toBeNull();

    // A chip and the period become conditions of the same search; no second filter logic.
    await user.click(screen.getByRole('button', { name: 'Channel 13', pressed: false }));
    await user.click(screen.getByRole('button', { name: '3 days' }));
    await waitFor(() => {
      const filter = lastRequest(api)?.filter;
      const children = filter !== undefined && 'children' in filter ? filter.children : [];
      expect(children).toContainEqual({ field: 'product', operator: 'eq', value: 'channel:13' });
      expect(children).toContainEqual(periodOf(3));
    });
  });

  it('applies the filter of the address on load, and ignores one that is not valid with a notice', async () => {
    const good = encodeFilter({ op: 'or', children: [{ field: 'channel', operator: 'eq', value: '13' }, { field: 'kind', operator: 'eq', value: 'animation' }] });
    window.history.replaceState(null, '', `/public?q=cloud&f=${good}`);
    const api = client(vi.fn(() => Promise.resolve(answer([IR]))));
    renderPage(api);
    await waitFor(() => {
      expect(lastRequest(api)).toBeDefined();
    });
    expect(lastRequest(api)?.filter).toEqual({
      op: 'and',
      children: [
        { field: 'title', operator: 'contains', value: 'cloud' },
        period,
        { op: 'or', children: [{ field: 'channel', operator: 'eq', value: '13' }, { field: 'kind', operator: 'eq', value: 'animation' }] },
      ],
    });
    expect(await screen.findByText('Showing: Title contains cloud and (Channel is 13 or Type is Animation)')).toBeInTheDocument();
    cleanup();

    const bad = encodeFilter({ field: 'path', operator: 'eq', value: 'x' });
    window.history.replaceState(null, '', `/public?f=${bad}`);
    const plain = client(vi.fn(() => Promise.resolve(answer([]))));
    renderPage(plain);
    expect(await screen.findByText('The filter in the address is not valid and was ignored.')).toBeInTheDocument();
    await screen.findByText('2 images');
    expect(plain.searchPublicGallery).not.toHaveBeenCalled();
    expect(window.location.search).toBe('');
  });

  it('says that too many searches were made and tries again', async () => {
    window.history.replaceState(null, '', '/public?q=cloud');
    const refused = new ApiClientError({ kind: 'api', code: 'api.rate_limited', status: 429, message: 'slow down' });
    const api = client(vi.fn<PublicGalleryClient['searchPublicGallery']>().mockRejectedValueOnce(refused).mockResolvedValue(answer([IR])));
    renderPage(api);
    expect(await screen.findByText('Too many requests were sent at once. Wait a moment and try again.')).toBeInTheDocument();
    await userEvent.setup().click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('1 image')).toBeInTheDocument();
    expect(screen.queryByText(/Too many requests/)).not.toBeInTheDocument();
  });

  it('marks a condition that is not complete and does not ask the server', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([]))));
    renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Filters' }));
    await user.click(screen.getByRole('button', { name: 'Add condition' }));
    await user.click(screen.getByRole('button', { name: 'Apply filters' }));
    expect(await screen.findByText('Complete or fix the highlighted conditions.')).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Value' })).toHaveAttribute('aria-invalid', 'true');
    expect(api.searchPublicGallery).not.toHaveBeenCalled();
    // A condition can be removed again.
    await user.click(screen.getByRole('button', { name: 'Remove condition' }));
    expect(screen.queryByRole('combobox', { name: 'Value' })).toBeNull();
  });

  it('stops offering conditions and groups at the limits of the page', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([]))));
    renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    await user.click(screen.getByRole('button', { name: 'Filters' }));
    const add = screen.getByRole('button', { name: 'Add condition' });
    for (let i = 0; i < 8; i += 1) await user.click(add);
    expect(screen.getAllByRole('combobox', { name: 'Field' })).toHaveLength(8);
    expect(add).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Add group' })).toBeDisabled();
  });

  it('says so when nothing matches and when the search fails', async () => {
    const search = vi.fn<PublicGalleryClient['searchPublicGallery']>(() => Promise.resolve(answer([])));
    const api = client(search);
    renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    const box = screen.getByRole('searchbox', { name: 'Search the gallery' });
    await user.type(box, 'zzz{Enter}');
    expect(await screen.findByText('No image matches these filters.')).toBeInTheDocument();
    search.mockImplementation(() => Promise.reject(new Error('down')));
    await user.clear(box);
    await user.type(box, 'yyy{Enter}');
    expect(await screen.findByText('The gallery could not be loaded.')).toBeInTheDocument();
  });

  it('loads the next page of a search', async () => {
    const search = vi.fn<PublicGalleryClient['searchPublicGallery']>((request) =>
      Promise.resolve(request.page === 2 ? { ...answer([IR]), page: 2, total: 2 } : { ...answer([FC], 2), total: 2 }),
    );
    const api = client(search);
    renderPage(api);
    await screen.findByText('2 images');
    const user = userEvent.setup();
    await user.type(screen.getByRole('searchbox', { name: 'Search the gallery' }), 'cloud{Enter}');
    await user.click(await screen.findByRole('button', { name: 'Load more' }));
    await waitFor(() => {
      expect(search).toHaveBeenLastCalledWith(expect.objectContaining({ page: 2 }), undefined);
    });
    expect(await screen.findAllByRole('button', { name: /^Open Channel 13, / })).not.toHaveLength(0);
    expect(screen.queryByRole('button', { name: 'Load more' })).toBeNull();
  });

  it('has no accessibility violations with the builder open', async () => {
    const api = client(vi.fn(() => Promise.resolve(answer([]))));
    const { container } = renderPage(api);
    await screen.findByText('2 images');
    fireEvent.click(screen.getByRole('button', { name: 'Filters' }));
    fireEvent.click(screen.getByRole('button', { name: 'Add condition' }));
    fireEvent.click(screen.getByRole('button', { name: 'Add group' }));
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});
