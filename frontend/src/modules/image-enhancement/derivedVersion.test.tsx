// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isProductDetail, isProductList } from '../../api/guards';
import type { ProductDetail, ProductFacets, ProductItem } from '../../api/types';
import { ThumbnailCard } from '../../components/ThumbnailCard';
import { installMatchMedia } from '../../test/matchMedia';
import { TestProviders } from '../../test/providers';
import { FilterBar } from '../image-gallery/FilterBar';
import { NO_FILTERS } from '../image-gallery/galleryView';
import { runsOf } from '../image-gallery/GroupedGrid';
import { ImageViewerPage, type ViewerServices } from '../image-viewer/ImageViewerPage';
import { KindCard } from '../product-catalog/ChannelCard';

const ORIGINAL = 'ab'.repeat(16);
const VERSION = 'ef'.repeat(16);

// Synthetic products of the shape of GET /api/v1/products (the backend contract is crates/swr-api/tests).
function item(id: string, changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id,
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
    timeFromReception: false,
    widthPx: 120,
    heightPx: 80,
    bitDepth: 8,
    reception: 'goes19',
    sizeBytes: 1_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    ...changes,
  };
}

const enhanced = (changes: Partial<ProductDetail> = {}) => item(VERSION, { productType: 'enhanced', derivedFrom: ORIGINAL, ...changes });

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

beforeEach(() => {
  installMatchMedia(false);
});

function card(product: ProductItem, language?: 'pt-BR') {
  return render(
    <MemoryRouter>
      <TestProviders language={language}>
        <ul>
          <ThumbnailCard product={product} to="/image-viewer" />
        </ul>
      </TestProviders>
    </MemoryRouter>,
  );
}

describe('the contract of an enhanced version', () => {
  it('reads the optional derivedFrom in the lists and the detail, and refuses one that is not text', () => {
    const list = { items: [item(ORIGINAL), enhanced()], total: 2, offset: 0, limit: 50, nextCursor: null };
    expect(isProductList(list)).toBe(true);
    expect(isProductDetail(enhanced())).toBe(true);
    expect(isProductDetail({ ...enhanced(), derivedFrom: 7 })).toBe(false);
  });
});

describe('the gallery card of an enhanced version', () => {
  it('says in words that it is an enhanced version and names its product type', () => {
    card(enhanced());
    expect(screen.getByText('Enhanced version')).toBeInTheDocument();
    expect(screen.getByText('Enhanced')).toHaveClass('thumb-type');
    expect(screen.queryByText('image-abi')).not.toBeInTheDocument();
  });

  it('is in Brazilian Portuguese', () => {
    card(enhanced(), 'pt-BR');
    expect(screen.getByText('Versão aprimorada')).toBeInTheDocument();
    expect(screen.getByText('Aprimorada')).toHaveClass('thumb-type');
  });

  it('has no such badge on a received image, whose type is shown as the index delivers it', () => {
    card(item(ORIGINAL));
    expect(screen.queryByText('Enhanced version')).not.toBeInTheDocument();
    expect(screen.getByText('image-abi')).toHaveClass('thumb-type');
  });
});

describe('the product type of an enhanced version', () => {
  const facets: ProductFacets = {
    satellite: { values: [], truncated: false },
    channel: { values: [], truncated: false },
    region: { values: [], truncated: false },
    type: { values: [{ value: 'enhanced', count: 2 }, { value: 'image-abi', count: 10 }], truncated: false },
    format: { values: [], truncated: false },
    status: { values: [], truncated: false },
    earliest: null,
    latest: null,
  };

  it('has a name in the filter options and in the chip of the active filter, in both languages', () => {
    for (const [language, name, criterion] of [
      [undefined, 'Enhanced', 'Product type'],
      ['pt-BR', 'Aprimorada', 'Tipo de produto'],
    ] as const) {
      const { unmount } = render(
        <TestProviders language={language}>
          <FilterBar filters={{ ...NO_FILTERS, type: ['enhanced'] }} facets={{ status: 'ready', facets }} onChange={vi.fn()} />
        </TestProviders>,
      );
      expect(screen.getByRole('checkbox', { name: new RegExp(`^${name}`) })).toBeChecked();
      expect(screen.getByText('image-abi')).toBeInTheDocument();
      expect(screen.getByText(`${criterion}: ${name}`)).toBeInTheDocument();
      unmount();
    }
  });

  it('is named in the catalog when the index holds it and no catalog describes it', () => {
    render(
      <MemoryRouter>
        <TestProviders>
          <ul>
            <KindCard satellite="goes-19" kind={{ described: false, id: 'enhanced', count: 3, latest: '2026-11-18T10:00:00.000Z' }} />
            <KindCard satellite="goes-19" kind={{ described: false, id: 'mystery', count: 1, latest: null }} />
          </ul>
        </TestProviders>
      </MemoryRouter>,
    );
    expect(screen.getByText('Enhanced versions')).toBeInTheDocument();
    expect(screen.getByText(/not a kind of product the station receives/)).toBeInTheDocument();
    expect(screen.getByText('Product type mystery')).toBeInTheDocument();
  });

  it('groups by type', () => {
    expect(runsOf([enhanced(), item(ORIGINAL)], 'type').map((run) => run.value)).toEqual(['enhanced', 'image-abi']);
  });
});

describe('the viewer of an enhanced version', () => {
  function services(found: ProductDetail) {
    const getProduct = vi.fn<ViewerServices['api']['getProduct']>((id) => {
      if (id === ORIGINAL) return Promise.resolve(item(ORIGINAL));
      if (id === VERSION) return Promise.resolve(found);
      return Promise.reject(new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'm', status: 404 }));
    });
    const getProductCoverage = vi.fn(() =>
      Promise.reject(new ApiClientError({ kind: 'api', code: 'image.coverage_unavailable', message: 'm', status: 404 })),
    );
    const getProductMetadata = vi.fn(() =>
      Promise.resolve({ fields: [], calibration: null, fieldsTruncated: false } as unknown as Awaited<
        ReturnType<NonNullable<ViewerServices['api']['getProductMetadata']>>
      >),
    );
    const getProductPixel = vi.fn();
    const value: ViewerServices = {
      api: {
        getProduct,
        getProductCoverage,
        getProductMetadata,
        getProductPixel,
        getProductNeighbors: () =>
          Promise.reject(new ApiClientError({ kind: 'api', code: 'image.not_in_listing', message: 'm', status: 404 })),
        getTilesManifest: () =>
          Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      },
      fetcher: () => Promise.resolve(new Response(new Uint8Array([1, 2, 3]), { headers: { 'Content-Type': 'image/png' } })),
      retryDelayMs: 0,
    };
    return { value, getProduct, getProductCoverage, getProductPixel };
  }

  async function open(found: ProductDetail, address = `/image-viewer?product=${VERSION}&page=2&size=24`, language?: 'pt-BR') {
    const s = services(found);
    const router = createMemoryRouter(
      [
        { path: '/image-viewer', element: <ImageViewerPage services={s.value} /> },
        { path: '/image-enhancement', element: <p>the enhancement</p> },
      ],
      { initialEntries: [address] },
    );
    render(
      <TestProviders language={language}>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    await settle();
    await settle();
    return { router, ...s };
  }

  beforeEach(() => {
    let next = 0;
    Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
    Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  });

  it('says it is an enhanced version of the received image and links to the original, keeping the gallery parameters', async () => {
    const { getProduct, getProductPixel } = await open(enhanced());
    const notice = screen.getByText('Enhanced version', { selector: '.alert-title' }).closest('.alert');
    if (!(notice instanceof HTMLElement)) throw new Error('notice');
    expect(within(notice).getByText(/Enhanced version of goes-19, Channel C13, Nov 14, 2026, 12:05:00 UTC\./)).toBeInTheDocument();
    expect(within(notice).getByText(/The original was not changed/)).toBeInTheDocument();
    expect(within(notice).getByRole('link', { name: 'Open the original in the viewer' })).toHaveAttribute(
      'href',
      `/image-viewer?page=2&size=24&product=${ORIGINAL}`,
    );
    expect(getProduct).toHaveBeenCalledWith(ORIGINAL, expect.anything());
    // Its type is named in the product information; it has no value under the cursor.
    expect(screen.getAllByText('Enhanced').length).toBeGreaterThan(0);
    expect(screen.queryByText(/Value under the cursor/)).not.toBeInTheDocument();
    expect(getProductPixel).not.toHaveBeenCalled();
    // The Enhance action stays: enhancing it makes a version of it.
    expect(screen.getByRole('link', { name: 'Enhance' })).toHaveAttribute('href', `/image-enhancement?page=2&size=24&product=${VERSION}`);
  });

  it('does not ask for the coverage of a version made from an incomplete image, and says the areas are not marked', async () => {
    const { getProductCoverage } = await open(enhanced({ status: 'incomplete' }));
    expect(getProductCoverage).not.toHaveBeenCalled();
    expect(screen.getByText(/The original was received incomplete, so this version is too/)).toBeInTheDocument();
    expect(screen.queryByText('Incomplete image')).not.toBeInTheDocument();
  });

  it('is in Brazilian Portuguese, and a received image has no such notice', async () => {
    await open(enhanced(), `/image-viewer?product=${VERSION}`, 'pt-BR');
    expect(screen.getByText('Abrir a original no visualizador')).toBeInTheDocument();
  });

  it('shows nothing of the kind for a received image', async () => {
    const plain = await open(item(ORIGINAL), `/image-viewer?product=${ORIGINAL}`);
    expect(plain.getProduct).toHaveBeenCalled();
    expect(screen.queryByText('Open the original in the viewer')).not.toBeInTheDocument();
    expect(screen.queryByText('Enhanced version')).not.toBeInTheDocument();
  });

  it('opens the original from the link', async () => {
    const user = userEvent.setup();
    const { router } = await open(enhanced());
    await user.click(screen.getByRole('link', { name: 'Open the original in the viewer' }));
    await settle();
    expect(router.state.location.search).toContain(`product=${ORIGINAL}`);
  });
});
