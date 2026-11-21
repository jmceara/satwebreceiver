// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isProductList, isProductsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { PRODUCTS_CHANNEL, type ProductFacets, type ProductItem, type ProductList, type ProductsChanged } from '../../api/types';
import { THUMBNAIL_RETRIES, THUMBNAIL_RETRY_DELAY_MS, contentUrl, thumbnailUrl } from '../../components/ThumbnailCard';
import { pagerItems } from '../../components/Pager';
import { CATALOGS } from '../../i18n/catalog';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ImageGalleryPage } from './ImageGalleryPage';
import type { GalleryServices } from './useGallery';

// Synthetic fixtures of the shape of GET /api/v1/products (the backend contract test is
// crates/swr-api/tests/products.rs); no real station data.
function item(n: number, changes: Partial<ProductItem> = {}): ProductItem {
  const hex = n.toString(16).padStart(32, '0');
  return {
    id: hex,
    satellite: 'goes-19',
    channel: `C${String(n).padStart(2, '0')}`,
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: `2026-11-14T12:${String(n % 60).padStart(2, '0')}:00.000Z`,
    timeFromReception: false,
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 16,
    reception: 'goes19',
    sizeBytes: 1_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    ...changes,
  };
}

const NO_FACETS: ProductFacets = {
  satellite: { values: [], truncated: false },
  channel: { values: [], truncated: false },
  region: { values: [], truncated: false },
  type: { values: [], truncated: false },
  format: { values: [], truncated: false },
  status: { values: [], truncated: false },
  earliest: null,
  latest: null,
};

function listOf(total: number, offset: number, limit: number): ProductList {
  const items = Array.from({ length: Math.max(0, Math.min(limit, total - offset)) }, (_, index) =>
    item(total - offset - index),
  );
  const next = offset + items.length;
  return { items, total, offset, limit, nextCursor: next < total ? `o${String(next)}` : null };
}

interface Harness {
  readonly services: GalleryServices;
  readonly load: ReturnType<typeof vi.fn<GalleryServices['api']['getProducts']>>;
  readonly facets: ReturnType<typeof vi.fn<GalleryServices['api']['getProductFacets']>>;
  /** Delivers a notice of the `products.indexed` channel. */
  readonly notify: (data: ProductsChanged) => void;
  readonly unsubscribed: () => boolean;
  readonly socket: SocketClient;
}

function harness(total: number | Error): Harness {
  const load = vi.fn<GalleryServices['api']['getProducts']>((query) =>
    total instanceof Error ? Promise.reject(total) : Promise.resolve(listOf(total, query.offset, query.limit)),
  );
  const facetsOf = vi.fn<GalleryServices['api']['getProductFacets']>(() => Promise.resolve(NO_FACETS));
  let listener: ((data: ProductsChanged) => void) | null = null;
  let active = false;
  const base = fakeSocketClient();
  const socket: SocketClient = {
    ...base,
    subscribe: ((channel: string, _accept: unknown, subscriber: { onEvent: (event: { data: ProductsChanged }) => void }) => {
      expect(channel).toBe(PRODUCTS_CHANNEL);
      active = true;
      listener = (data) => {
        subscriber.onEvent({ data });
      };
      return () => {
        active = false;
      };
    }) as SocketClient['subscribe'],
  };
  return {
    services: { api: { getProducts: load, getProductFacets: facetsOf }, socket },
    load,
    facets: facetsOf,
    notify: (data) => {
      act(() => {
        listener?.(data);
      });
    },
    unsubscribed: () => !active,
    socket,
  };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

async function open(h: Harness, address = '/image-gallery', language?: 'pt-BR') {
  const router = createMemoryRouter(
    [{ path: '/image-gallery', element: <ImageGalleryPage services={h.services} /> }, { path: '*', element: <p>elsewhere</p> }],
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

describe('the product guards', () => {
  it('accept the documented shapes and refuse a wrong field', () => {
    const list = listOf(3, 0, 50);
    expect(isProductList(list)).toBe(true);
    expect(isProductList({ ...list, total: 'many' })).toBe(false);
    expect(isProductList({ ...list, items: [{ ...item(1), status: 'done' }] })).toBe(false);
    expect(isProductList({ ...list, items: [{ ...item(1), widthPx: undefined }] })).toBe(false);
    expect(isProductList({ ...list, items: [{ ...item(1), relayedVia: 'goes-19' }] })).toBe(true);
    expect(isProductList({ ...list, items: [{ ...item(1), relayedVia: 19 }] })).toBe(false);
    expect(isProductsChanged({ event: 'indexed', id: 'a'.repeat(32) })).toBe(true);
    expect(isProductsChanged({ event: 'reindexed', id: null })).toBe(true);
    expect(isProductsChanged({ event: 'other', id: null })).toBe(false);
  });
});

describe('the pager steps', () => {
  it('number every page up to seven and leave gaps after that', () => {
    expect(pagerItems(1, 1)).toEqual([1]);
    expect(pagerItems(3, 7)).toEqual([1, 2, 3, 4, 5, 6, 7]);
    expect(pagerItems(1, 20)).toEqual([1, 2, 3, 4, 'gap', 20]);
    expect(pagerItems(10, 20)).toEqual([1, 'gap', 9, 10, 11, 'gap', 20]);
    expect(pagerItems(20, 20)).toEqual([1, 'gap', 17, 18, 19, 20]);
    expect(pagerItems(4, 20)).toEqual([1, 2, 3, 4, 5, 'gap', 20]);
  });
});

describe('the Image Gallery', () => {
  beforeEach(() => {
    vi.useRealTimers();
  });

  it('lists the images with their facts, newest first, as links to the viewer', async () => {
    const h = harness(5);
    await open(h);
    expect(h.load).toHaveBeenCalledWith({ media: 'image', limit: 24, offset: 0 }, expect.anything());
    expect(screen.getByRole('heading', { level: 1, name: 'Image Gallery' })).toBeInTheDocument();
    const grid = screen.getByRole('list', { name: 'Received images' });
    const cards = within(grid).getAllByRole('listitem');
    expect(cards).toHaveLength(5);
    const first = within(cards[0] as HTMLElement);
    expect(first.getByText(/goes-19/, { selector: '.thumb-title' })).toHaveTextContent('goes-19 · Channel C05');
    expect(first.getByText('Full Disk')).toBeInTheDocument();
    expect(first.getByText('image-abi')).toBeInTheDocument();
    expect(first.getByText('Complete')).toBeInTheDocument();
    // The time is UTC, in mono, with its zone written.
    const time = first.getByText(/UTC/);
    expect(time.tagName).toBe('TIME');
    expect(time).toHaveAttribute('datetime', '2026-11-14T12:05:00.000Z');
    const link = first.getByRole('link');
    expect(link).toHaveAttribute('href', `/image-viewer?product=${'5'.padStart(32, '0')}&page=1&size=24`);
    // The thumbnail is the one of the server, lazy, with a text alternative.
    const image = (cards[0] as HTMLElement).querySelector('img');
    expect(image).toHaveAttribute('src', thumbnailUrl('5'.padStart(32, '0')));
    expect(image).toHaveAttribute('loading', 'lazy');
    // The link is named by its visible text; the image is decorative next to it.
    expect(image).toHaveAttribute('alt', '');
    expect(link).toHaveAccessibleName(/goes-19.*Channel C05.*Full Disk.*UTC.*image-abi.*Complete/);
    expect(screen.getByText('5 images')).toBeInTheDocument();
    // One page: no pager.
    expect(screen.queryByRole('navigation', { name: 'Pagination' })).not.toBeInTheDocument();
  });

  it('names the satellite of an image relayed through another reception, and only for those (task 243)', async () => {
    const h = harness(2);
    h.load.mockResolvedValue({
      ...listOf(2, 0, 24),
      items: [item(2, { satellite: 'goes-18', relayedVia: 'goes-19' }), item(1)],
    });
    await open(h);
    const cards = within(screen.getByRole('list', { name: 'Received images' })).getAllByRole('listitem');
    const relayed = within(cards[0] as HTMLElement);
    expect(relayed.getByText(/goes-18/, { selector: '.thumb-title' })).toHaveTextContent('goes-18 · Channel C02');
    expect(relayed.getByText('Relayed via goes-19')).toBeInTheDocument();
    expect(within(cards[1] as HTMLElement).queryByText(/Relayed via/)).toBeNull();
  });

  it('marks an incomplete image and one whose time is the time of reception', async () => {
    const h = harness(1);
    h.load.mockResolvedValue({
      ...listOf(1, 0, 24),
      items: [item(1, { status: 'incomplete', timeFromReception: true, satellite: null, channel: null, region: null })],
    });
    await open(h);
    const grid = within(screen.getByRole('list', { name: 'Received images' }));
    expect(grid.getByText('Incomplete')).toBeInTheDocument();
    expect(grid.getByText('time of reception')).toBeInTheDocument();
    expect(screen.getAllByText(/unknown/).length).toBeGreaterThan(0);
  });

  it('names a card without a channel by its title, else by its product type, never "unknown" (task 270)', async () => {
    const h = harness(2);
    h.load.mockResolvedValue({
      ...listOf(2, 0, 24),
      items: [item(1, { channel: null, title: 'ACHA' }), item(2, { channel: null, productType: 'image-other' })],
    });
    await open(h);
    const titles = screen.getAllByText(/goes-19/, { selector: '.thumb-title' }).map((node) => node.textContent);
    expect(titles).toEqual(['goes-19 · ACHA', 'goes-19 · image-other']);
    expect(within(screen.getByRole('list', { name: 'Received images' })).queryByText(/unknown/)).toBeNull();
  });

  it('pages on the server and keeps the page in the address', async () => {
    const h = harness(60);
    const { router } = await open(h, '/image-gallery?page=2&size=24');
    expect(h.load).toHaveBeenCalledWith({ media: 'image', limit: 24, offset: 24 }, expect.anything());
    const pager = screen.getByRole('navigation', { name: 'Pagination' });
    expect(within(pager).getByRole('button', { name: 'Page 2' })).toHaveAttribute('aria-current', 'page');
    fireEvent.click(within(pager).getByRole('button', { name: 'Next page' }));
    await settle();
    await settle();
    expect(router.state.location.search).toBe('?page=3&size=24');
    expect(h.load).toHaveBeenLastCalledWith({ media: 'image', limit: 24, offset: 48 }, expect.anything());
    // Back restores the previous page: the address is the state.
    await act(async () => {
      await router.navigate(-1);
    });
    await settle();
    expect(h.load).toHaveBeenLastCalledWith({ media: 'image', limit: 24, offset: 24 }, expect.anything());
    // A new size starts again from the first page.
    fireEvent.change(screen.getByLabelText('Images per page'), { target: { value: '48' } });
    await settle();
    expect(router.state.location.search).toBe('?page=1&size=48');
  });

  it('ignores a page or size that makes no sense and goes to the last page when it is past the end', async () => {
    const h = harness(30);
    const { router } = await open(h, '/image-gallery?page=abc&size=7');
    expect(h.load).toHaveBeenCalledWith({ media: 'image', limit: 24, offset: 0 }, expect.anything());
    await act(async () => {
      await router.navigate('/image-gallery?page=99&size=24');
    });
    await settle();
    await settle();
    expect(router.state.location.search).toBe('?page=2&size=24');
  });

  it('says there are no images and points to the receptions, listing nothing', async () => {
    const h = harness(0);
    await open(h);
    expect(screen.getByText('No images received yet')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: 'Received images' })).not.toBeInTheDocument();
    expect(document.querySelector('.thumb-image')).not.toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Go to the receptions' })).toHaveAttribute('href', '/pipeline-manager');
  });

  it('shows an error block with a retry when the list cannot be read', async () => {
    const h = harness(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null }));
    await open(h);
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    expect(h.load).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(h.load).toHaveBeenCalledTimes(2);
  });

  it('shows a skeleton while the first page loads', async () => {
    const h = harness(3);
    h.load.mockImplementation(() => new Promise(() => undefined));
    await open(h);
    expect(screen.getByRole('list', { name: 'Loading images' })).toHaveAttribute('aria-busy', 'true');
    expect(document.querySelector('.thumb-image')).not.toBeInTheDocument();
  });

  it('tells that new images may be available and loads them only when asked, never moving the grid', async () => {
    const h = harness(3);
    await open(h);
    expect(screen.queryByText('New images may be available.')).not.toBeInTheDocument();
    h.notify({ event: 'indexed', id: 'a'.repeat(32) });
    expect(screen.getByText('New images may be available.')).toBeInTheDocument();
    // The grid is what it was: nothing was requested.
    expect(h.load).toHaveBeenCalledTimes(1);
    fireEvent.click(screen.getByRole('button', { name: 'Show newest' }));
    await settle();
    expect(h.load).toHaveBeenCalledTimes(2);
    expect(screen.queryByText('New images may be available.')).not.toBeInTheDocument();
  });

  it('does not show the notice away from the first page, and stops listening when left', async () => {
    const h = harness(60);
    const { unmount } = await open(h, '/image-gallery?page=2');
    h.notify({ event: 'indexed', id: null });
    expect(screen.queryByText('New images may be available.')).not.toBeInTheDocument();
    unmount();
    expect(h.unsubscribed()).toBe(true);
  });

  it('has the same texts in Brazilian Portuguese', async () => {
    const h = harness(0);
    await open(h, '/image-gallery', 'pt-BR');
    expect(screen.getByText('Nenhuma imagem recebida ainda')).toBeInTheDocument();
    const en = CATALOGS['en'] as unknown as Record<string, Record<string, unknown>>;
    const pt = CATALOGS['pt-BR'] as unknown as Record<string, Record<string, unknown>>;
    for (const group of ['gallery', 'pager']) {
      expect(Object.keys(pt[group] ?? {}).sort()).toEqual(Object.keys(en[group] ?? {}).sort());
    }
  });

  it('has no accessibility violation in either theme', async () => {
    const h = harness(60);
    const router = createMemoryRouter([{ path: '/image-gallery', element: <ImageGalleryPage services={h.services} /> }], {
      initialEntries: ['/image-gallery?page=2'],
    });
    await expectAccessibleInBothThemes(
      <TestProviders socketClient={h.socket}>
        <RouterProvider router={router} />
      </TestProviders>,
    );
  });
});

describe('a thumbnail that is not ready', () => {
  beforeEach(() => {
    vi.useFakeTimers();
  });
  afterEach(() => {
    vi.useRealTimers();
  });

  it('is asked for again a few times and then leaves a neutral placeholder with the product type', async () => {
    const h = harness(1);
    h.load.mockResolvedValue({ ...listOf(1, 0, 24), items: [item(1, { productType: 'image-other' })] });
    const router = createMemoryRouter([{ path: '/image-gallery', element: <ImageGalleryPage services={h.services} /> }], {
      initialEntries: ['/image-gallery'],
    });
    render(
      <TestProviders socketClient={h.socket}>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10);
    });
    const id = '1'.padStart(32, '0');
    expect(document.querySelector('.thumb-image') as HTMLElement).toHaveAttribute('src', thumbnailUrl(id));
    for (let attempt = 1; attempt <= THUMBNAIL_RETRIES; attempt += 1) {
      fireEvent.error(document.querySelector('.thumb-image') as HTMLElement);
      await act(async () => {
        await vi.advanceTimersByTimeAsync(THUMBNAIL_RETRY_DELAY_MS + 10);
      });
      expect(document.querySelector('.thumb-image') as HTMLElement).toHaveAttribute('src', `${thumbnailUrl(id)}?retry=${String(attempt)}`);
    }
    // The thumbnail never came: the image itself is tried once before the placeholder stays.
    fireEvent.error(document.querySelector('.thumb-image') as HTMLElement);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(document.querySelector('.thumb-image') as HTMLElement).toHaveAttribute('src', contentUrl(id));
    fireEvent.error(document.querySelector('.thumb-image') as HTMLElement);
    await act(async () => {
      await vi.advanceTimersByTimeAsync(10);
    });
    expect(document.querySelector('.thumb-image')).not.toBeInTheDocument();
    const card = screen.getByRole('listitem');
    expect(within(card).getByText('image-other', { selector: '.thumb-placeholder-text' })).toBeInTheDocument();
    expect(within(card).getByText('No preview available')).toBeInTheDocument();
    // The card is still a link to the viewer.
    expect(within(card).getByRole('link')).toHaveAttribute('href', `/image-viewer?product=${id}&page=1&size=24`);
  });
});
