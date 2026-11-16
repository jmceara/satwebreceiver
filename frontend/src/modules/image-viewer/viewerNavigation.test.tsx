// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ProductDetail, ProductNeighbors } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, type ViewerServices } from './ImageViewerPage';
import { listingParams, pageOf, viewerSearch } from './listing';

const id = (n: number): string => n.toString(16).padStart(32, '0');
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

function product(n: number, changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: id(n),
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
    timeFromReception: false,
    widthPx: 4000,
    heightPx: 3000,
    bitDepth: 16,
    reception: 'goes19',
    sizeBytes: 1000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    ...changes,
  };
}

/** A listing of `total` products numbered 1..total in listing order; the neighbors are the adjacent numbers. */
function listing(total: number, dimensions: (n: number) => { widthPx: number; heightPx: number } = () => ({ widthPx: 4000, heightPx: 3000 })) {
  const getProduct = vi.fn<ViewerServices['api']['getProduct']>((identifier) =>
    Promise.resolve(product(Number.parseInt(identifier, 16), dimensions(Number.parseInt(identifier, 16)))),
  );
  const getProductNeighbors = vi.fn<ViewerServices['api']['getProductNeighbors']>((identifier) => {
    const n = Number.parseInt(identifier, 16);
    if (n < 1 || n > total) {
      return Promise.reject(new ApiClientError({ kind: 'api', code: 'image.not_in_listing', message: 'm', status: 404 }));
    }
    const neighbors: ProductNeighbors = {
      previous: n > 1 ? id(n - 1) : null,
      next: n < total ? id(n + 1) : null,
      position: n,
      total,
    };
    return Promise.resolve(neighbors);
  });
  const getTilesManifest = vi.fn<ViewerServices['api']['getTilesManifest']>(() =>
    Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
  );
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/jpeg', 'Content-Length': String(PNG.byteLength) } })),
  );
  const services: ViewerServices = { api: { getProduct, getProductNeighbors, getTilesManifest }, fetcher, retryDelayMs: 0 };
  return { services, getProduct, getProductNeighbors };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(services: ViewerServices, address: string) {
  const router = createMemoryRouter(
    [
      { path: '/image-viewer', element: <ImageViewerPage services={services} /> },
      { path: '/image-gallery', element: <p>the gallery</p> },
    ],
    { initialEntries: [address] },
  );
  const rendered = render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return { router, ...rendered };
}

const loadPicture = async () => {
  const image = screen.getByRole('img', { name: /goes-19/ });
  Object.defineProperty(image, 'naturalWidth', { value: 2048, configurable: true });
  Object.defineProperty(image, 'naturalHeight', { value: 1536, configurable: true });
  fireEvent.load(image);
  await settle();
};

const percent = (): string => (document.querySelector('.viewer-zoom-level')?.textContent ?? '').replace(/\s/g, ' ');

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600));
});

afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the listing in the address', () => {
  it('carries the filters and the sort of the list and nothing else', () => {
    const params = new URLSearchParams('product=x&page=3&size=48&channel=C13&sort=satellite&order=asc&junk=1&from=');
    expect(listingParams(params).toString()).toBe('media=image&channel=C13&sort=satellite&order=asc');
  });

  it('puts the gallery page that holds the product in the address, across a page boundary', () => {
    expect(pageOf(24, 24)).toBe(1);
    expect(pageOf(25, 24)).toBe(2);
    expect(pageOf(1, 96)).toBe(1);
    const current = new URLSearchParams(`product=${id(24)}&page=1&size=24&channel=C13`);
    expect(new URLSearchParams(viewerSearch(current, id(25), 25)).get('page')).toBe('2');
    expect(new URLSearchParams(viewerSearch(current, id(25), 25)).get('channel')).toBe('C13');
    expect(new URLSearchParams(viewerSearch(current, id(25), 25)).get('product')).toBe(id(25));
    // Without a page size there is no page to compute: the address keeps what it had.
    expect(viewerSearch(new URLSearchParams(`product=${id(1)}`), id(2), 2)).toBe(`?product=${id(2)}`);
  });
});

describe('previous and next image', () => {
  it('asks the server for the neighbors under the filters and sort of the address', async () => {
    const h = listing(100);
    await open(h.services, `/image-viewer?product=${id(24)}&page=1&size=24&channel=C13&sort=time&order=desc`);
    expect(h.getProductNeighbors).toHaveBeenCalledTimes(1);
    const call = h.getProductNeighbors.mock.calls[0];
    expect(call?.[0]).toBe(id(24));
    expect(call?.[1].toString()).toBe('media=image&channel=C13&sort=time&order=desc');
    expect(screen.getByText('Image 24 of 100')).toBeInTheDocument();
  });

  it('goes to the next image across a page boundary, keeps the listing and gives the focus back', async () => {
    const user = userEvent.setup();
    const h = listing(100);
    const { router } = await open(h.services, `/image-viewer?product=${id(24)}&page=1&size=24&channel=C13`);
    await user.click(screen.getByRole('button', { name: 'Next image' }));
    await settle();
    await settle();
    const search = new URLSearchParams(router.state.location.search);
    expect(search.get('product')).toBe(id(25));
    expect(search.get('page')).toBe('2');
    expect(search.get('size')).toBe('24');
    expect(search.get('channel')).toBe('C13');
    expect(screen.getByText('Image 25 of 100')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Next image' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: 'Previous image' }));
    await settle();
    await settle();
    expect(new URLSearchParams(router.state.location.search).get('page')).toBe('1');
    expect(screen.getByText('Image 24 of 100')).toBeInTheDocument();
    // The history is the way back: back leads to the image before.
    await act(async () => {
      await router.navigate(-1);
    });
    await settle();
    await settle();
    expect(new URLSearchParams(router.state.location.search).get('product')).toBe(id(25));
    expect(screen.getByText('Image 25 of 100')).toBeInTheDocument();
  });

  it('disables previous at the first image and next at the last, and the shortcut does nothing there', async () => {
    const user = userEvent.setup();
    const h = listing(3);
    const { router, unmount } = await open(h.services, `/image-viewer?product=${id(1)}`);
    await loadPicture();
    expect(screen.getByRole('button', { name: 'Previous image' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Next image' })).toBeEnabled();
    document.querySelector<HTMLElement>('.viewer-stage')?.focus();
    await user.keyboard('p');
    expect(new URLSearchParams(router.state.location.search).get('product')).toBe(id(1));
    unmount();

    const last = await open(h.services, `/image-viewer?product=${id(3)}`);
    await loadPicture();
    expect(screen.getByRole('button', { name: 'Next image' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Previous image' })).toBeEnabled();
    document.querySelector<HTMLElement>('.viewer-stage')?.focus();
    await user.keyboard('n');
    expect(new URLSearchParams(last.router.state.location.search).get('product')).toBe(id(3));
  });

  it('moves with the N and P keys', async () => {
    const user = userEvent.setup();
    const h = listing(10);
    const { router } = await open(h.services, `/image-viewer?product=${id(5)}`);
    await loadPicture();
    document.querySelector<HTMLElement>('.viewer-stage')?.focus();
    await user.keyboard('n');
    await settle();
    await settle();
    expect(new URLSearchParams(router.state.location.search).get('product')).toBe(id(6));
    expect(screen.getByText('Image 6 of 10')).toBeInTheDocument();
  });

  it('keeps the image and its position when the page is reloaded (the same address)', async () => {
    const h = listing(10);
    const first = await open(h.services, `/image-viewer?product=${id(7)}&page=1&size=24&sort=satellite&order=asc`);
    expect(screen.getByText('Image 7 of 10')).toBeInTheDocument();
    first.unmount();
    h.getProductNeighbors.mockClear();
    await open(h.services, `/image-viewer?product=${id(7)}&page=1&size=24&sort=satellite&order=asc`);
    expect(screen.getByText('Image 7 of 10')).toBeInTheDocument();
    expect(h.getProductNeighbors.mock.calls[0]?.[1].toString()).toBe('media=image&sort=satellite&order=asc');
  });

  it('disables both and says why for an image that is not part of the listing', async () => {
    const h = listing(10);
    await open(h.services, `/image-viewer?product=${id(50)}`);
    expect(screen.getByRole('button', { name: 'Previous image' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Next image' })).toBeDisabled();
    expect(screen.getByText(/not part of the listing/)).toBeInTheDocument();
  });

  it('keeps working without the neighbors when the query fails', async () => {
    const h = listing(10);
    h.getProductNeighbors.mockRejectedValue(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null }));
    await open(h.services, `/image-viewer?product=${id(5)}`);
    expect(screen.getByRole('button', { name: 'Next image' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Zoom in' })).toBeInTheDocument();
  });
});

describe('keep the view', () => {
  it('keeps zoom and position for an image of the same size, and fits one of another size', async () => {
    const user = userEvent.setup();
    const h = listing(3, (n) => (n === 3 ? { widthPx: 2000, heightPx: 1000 } : { widthPx: 4000, heightPx: 3000 }));
    await open(h.services, `/image-viewer?product=${id(1)}`);
    await loadPicture();
    await user.click(screen.getByRole('switch', { name: 'Keep the view for an image of the same size' }));
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    expect(percent()).toBe('100 %');
    await user.click(screen.getByRole('button', { name: 'Next image' }));
    await settle();
    await settle();
    expect(screen.getByText('Image 2 of 3')).toBeInTheDocument();
    await loadPicture();
    expect(percent()).toBe('100 %');
    await user.click(screen.getByRole('button', { name: 'Next image' }));
    await settle();
    await settle();
    await loadPicture();
    expect(screen.getByText('Image 3 of 3')).toBeInTheDocument();
    // 2000 x 1000 in an 800 x 600 area: fit is 40 %.
    expect(percent()).toBe('40 %');
  });

  it('opens the next image fitted when the toggle is off', async () => {
    const user = userEvent.setup();
    const h = listing(3);
    await open(h.services, `/image-viewer?product=${id(1)}`);
    await loadPicture();
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await user.click(screen.getByRole('button', { name: 'Next image' }));
    await settle();
    await settle();
    await loadPicture();
    await waitFor(() => {
      expect(percent()).toBe('20 %');
    });
  });
});
