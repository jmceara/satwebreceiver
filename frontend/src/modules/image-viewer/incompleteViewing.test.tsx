// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isProductCoverage, isProductList } from '../../api/guards';
import type { ProductCompleteness, ProductCoverage, ProductDetail, ProductsChanged } from '../../api/types';
import { ThumbnailCard } from '../../components/ThumbnailCard';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, LIVE_REFRESH_MS, type ViewerServices } from './ImageViewerPage';

const ID = 'ab'.repeat(16);
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: ID,
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'incomplete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
    timeFromReception: false,
    widthPx: 4000,
    heightPx: 3000,
    bitDepth: 8,
    reception: 'goes19',
    sizeBytes: 1_000_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    completeness: { segmentsReceived: 14, segmentsExpected: 16 },
    ...changes,
  };
}

// A synthetic coverage of the shape of GET /api/v1/products/{id}/coverage (the backend contract test
// is crates/swr-api/tests/products.rs): lines 1000 to 1499 of a 4000 x 3000 image were not received.
function coverage(changes: Partial<ProductCoverage> = {}): ProductCoverage {
  return {
    id: ID,
    status: 'incomplete',
    known: true,
    segmentsExpected: 16,
    segmentsReceived: 14,
    missingSegments: [6, 7],
    missingRegions: [{ x: 0, y: 1000, width: 4000, height: 500, kind: 'missing' }],
    regionsComplete: true,
    missingLines: 500,
    filledLines: null,
    widthPx: 4000,
    heightPx: 3000,
    closedBy: 'superseded',
    reason: 'segments missing; filled',
    ...changes,
  };
}

const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

interface Harness {
  readonly services: ViewerServices;
  readonly getProduct: ReturnType<typeof vi.fn<ViewerServices['api']['getProduct']>>;
  readonly getCoverage: ReturnType<typeof vi.fn<NonNullable<ViewerServices['api']['getProductCoverage']>>>;
  readonly fetcher: ReturnType<typeof vi.fn<typeof fetch>>;
  /** Delivers a notice of the `products.indexed` channel. */
  readonly notify: (data: ProductsChanged) => void;
  readonly unsubscribed: () => boolean;
  /** What the server answers next. */
  readonly now: { product: ProductDetail; coverage: ProductCoverage | Error };
}

function harness(found: ProductDetail, covered: ProductCoverage | Error): Harness {
  const now = { product: found, coverage: covered };
  const getProduct = vi.fn<ViewerServices['api']['getProduct']>(() => Promise.resolve(now.product));
  const getCoverage = vi.fn<NonNullable<ViewerServices['api']['getProductCoverage']>>(() =>
    now.coverage instanceof Error ? Promise.reject(now.coverage) : Promise.resolve(now.coverage),
  );
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/png', 'Content-Length': String(PNG.byteLength) } })),
  );
  let listener: ((data: ProductsChanged) => void) | null = null;
  let active = false;
  const socket: NonNullable<ViewerServices['socket']> = {
    subscribe: ((_channel: string, _accept: unknown, subscriber: { onEvent: (event: { data: ProductsChanged }) => void }) => {
      active = true;
      listener = (data) => {
        subscriber.onEvent({ data });
      };
      return () => {
        active = false;
      };
    }) as NonNullable<ViewerServices['socket']>['subscribe'],
  };
  return {
    services: {
      api: {
        getProduct,
        getProductCoverage: getCoverage,
        getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
        getTilesManifest: () =>
          Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      },
      socket,
      fetcher,
      retryDelayMs: 0,
    },
    getProduct,
    getCoverage,
    fetcher,
    notify: (data) => {
      act(() => {
        listener?.(data);
      });
    },
    unsubscribed: () => !active,
    now,
  };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: Harness, language?: 'pt-BR') {
  const router = createMemoryRouter([{ path: '/image-viewer', element: <ImageViewerPage services={h.services} /> }], {
    initialEntries: [`/image-viewer?product=${ID}`],
  });
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  // Shows the picture on screen: its natural size is the rendition's.
  const image = screen.getByRole('img', { name: /goes-19/ });
  Object.defineProperty(image, 'naturalWidth', { value: 2048, configurable: true });
  Object.defineProperty(image, 'naturalHeight', { value: 1536, configurable: true });
  fireEvent.load(image);
  await settle();
  return { ...view, user: userEvent.setup() };
}

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  // The area is 800 x 600 CSS pixels; the image is 4000 x 3000, so "fit" is 20 %.
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600));
});

afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

const fact = (label: string): HTMLElement => screen.getByText(label, { selector: 'dt' }).nextElementSibling as HTMLElement;
const overlay = (): SVGSVGElement => {
  const found = document.querySelector<SVGSVGElement>('.missing-areas');
  if (found === null) throw new Error('no overlay');
  return found;
};
const percent = (): string => (document.querySelector('.viewer-zoom-level')?.textContent ?? '').replace(/\s/g, ' ');

describe('the coverage guard', () => {
  it('accepts the shape of the coverage resource and refuses a broken one', () => {
    expect(isProductCoverage(coverage())).toBe(true);
    expect(isProductCoverage(coverage({ known: false, missingRegions: [], segmentsExpected: null, segmentsReceived: null }))).toBe(true);
    expect(isProductCoverage({ ...coverage(), missingRegions: [{ x: 0, y: 1, width: 2 }] })).toBe(false);
    expect(isProductCoverage({ ...coverage(), known: 'yes' })).toBe(false);
    expect(isProductCoverage({ ...coverage(), status: 'done' })).toBe(false);
  });

  it('accepts the completeness of a product in a list, present or absent', () => {
    const list = (items: readonly object[]) => ({ items, total: items.length, offset: 0, limit: 50, nextCursor: null });
    expect(isProductList(list([product(), product({ status: 'complete', completeness: undefined })]))).toBe(true);
    expect(isProductList(list([{ ...product(), completeness: { segmentsReceived: 'x', segmentsExpected: null } }]))).toBe(false);
  });
});

describe('the missing areas of an incomplete image', () => {
  it('are marked over the picture with a legend and the real counts, and the received data is what is shown', async () => {
    const h = harness(product(), coverage());
    await open(h);
    // The rendition of the received data is asked for, not the preview with its fill.
    expect(h.fetcher.mock.calls.map(([input]) => urlOf(input))).toContain(`/api/v1/products/${ID}/image?maxSide=2048`);
    const svg = overlay();
    expect(svg).toHaveAttribute('viewBox', '0 0 4000 3000');
    expect(svg).toHaveAttribute('aria-hidden', 'true');
    const rects = svg.querySelectorAll('rect[data-kind]');
    expect(rects).toHaveLength(1);
    expect(rects[0]).toHaveAttribute('x', '0');
    expect(rects[0]).toHaveAttribute('y', '1000');
    expect(rects[0]).toHaveAttribute('width', '4000');
    expect(rects[0]).toHaveAttribute('height', '500');
    // The state is said in text, not only by the pattern.
    const legend = screen.getByRole('group', { name: 'Areas not received' });
    expect(legend).toHaveTextContent('Not received');
    expect(legend).toHaveTextContent('1 area not received (500 lines)');
    expect(fact('Completeness')).toHaveTextContent('14 of 16 segments');
    expect(screen.getByText('Why it is incomplete')).toBeInTheDocument();
    expect(screen.getByText('Segments were not received.')).toBeInTheDocument();
    expect(screen.getByText(/newer image of the same product started/)).toBeInTheDocument();
    expect(fact('Completeness').textContent).not.toMatch(/%/);
    expect(screen.getByRole('group', { name: 'Areas not received' }).textContent).not.toMatch(/%/);
  });

  it('count the lines of areas that share them once (partial line blocks)', async () => {
    // A Meteor LRPT channel image (task 302): one whole line block missing and two runs of
    // segments of another block, plus a run continued into the next block.
    const h = harness(
      product({ widthPx: 1568, heightPx: 32 }),
      coverage({
        missingRegions: [
          { x: 0, y: 0, width: 1568, height: 8, kind: 'missing' },
          { x: 0, y: 8, width: 224, height: 8, kind: 'missing' },
          { x: 1344, y: 8, width: 224, height: 16, kind: 'missing' },
        ],
        widthPx: 1568,
        heightPx: 32,
      }),
    );
    await open(h);
    expect(overlay().querySelectorAll('rect[data-kind]')).toHaveLength(3);
    const legend = screen.getByRole('group', { name: 'Areas not received' });
    expect(legend).toHaveTextContent('3 areas not received (24 lines)');
  });

  it('are plain, and still visibly empty, when the pattern is hidden', async () => {
    const h = harness(product(), coverage());
    const { user } = await open(h);
    expect(overlay()).toHaveAttribute('data-pattern', 'on');
    expect(overlay().querySelector('pattern')).not.toBeNull();
    expect(overlay().querySelector('rect[data-kind]')).toHaveAttribute('fill');
    await user.click(screen.getByRole('button', { name: 'Hide pattern' }));
    expect(overlay()).toHaveAttribute('data-pattern', 'off');
    expect(overlay().querySelector('pattern')).toBeNull();
    const region = overlay().querySelector('rect[data-kind]');
    expect(region).toHaveClass('missing-areas-fill');
    expect(region).not.toHaveAttribute('fill');
    await user.click(screen.getByRole('button', { name: 'Show pattern' }));
    expect(overlay()).toHaveAttribute('data-pattern', 'on');
  });

  it('follow the zoom and the pan: the overlay layer has the transform of the picture layer', async () => {
    const h = harness(product(), coverage());
    const { user } = await open(h);
    const layers = () => ({
      picture: document.querySelector<HTMLElement>('.viewer-layer:not(.viewer-overlay-layer)'),
      areas: document.querySelector<HTMLElement>('.viewer-overlay-layer'),
    });
    expect(percent()).toBe('20 %');
    expect(layers().areas?.style.width).toBe('4000px');
    expect(layers().areas?.style.transform).toBe(layers().picture?.style.transform);
    const step = overlay().querySelector('pattern')?.getAttribute('width');
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    expect(percent()).not.toBe('20 %');
    expect(layers().areas?.style.transform).toBe(layers().picture?.style.transform);
    expect(layers().areas?.style.transform).toMatch(/scale\(/);
    // The hatch keeps its size on the screen, so its step in image pixels shrinks as the zoom grows.
    expect(Number(overlay().querySelector('pattern')?.getAttribute('width'))).toBeLessThan(Number(step));
    // The regions stay where the image says they are.
    expect(overlay().querySelector('rect[data-kind]')).toHaveAttribute('y', '1000');
    fireEvent.keyDown(document.querySelector('.viewer-stage') as HTMLElement, { key: 'ArrowRight' });
    expect(layers().areas?.style.transform).toBe(layers().picture?.style.transform);
  });

  it('say so when the list is not complete', async () => {
    await open(harness(product(), coverage({ regionsComplete: false })));
    expect(screen.getByText('The list of missing areas is not complete: some missing parts are not marked.')).toBeInTheDocument();
  });

  it('are not drawn when the product does not say which parts are missing, and the page says so', async () => {
    const unknown = coverage({
      known: false,
      missingRegions: [],
      missingSegments: [],
      segmentsExpected: null,
      segmentsReceived: null,
      closedBy: null,
      reason: null,
    });
    await open(harness(product({ completeness: { segmentsReceived: null, segmentsExpected: null } }), unknown));
    expect(document.querySelector('.missing-areas')).toBeNull();
    expect(screen.queryByRole('group', { name: 'Areas not received' })).not.toBeInTheDocument();
    expect(screen.getByText(/does not say which parts are missing/)).toBeInTheDocument();
    expect(fact('Completeness')).toHaveTextContent('Segment count not available');
    expect(fact('Completeness').textContent).not.toMatch(/%/);
  });

  it('are not drawn when the coverage cannot be read, and the image is still shown as stored', async () => {
    const failing = new ApiClientError({ kind: 'api', code: 'image.index_unavailable', message: 'm', status: 503 });
    await open(harness(product(), failing));
    expect(document.querySelector('.missing-areas')).toBeNull();
    expect(screen.getByRole('img', { name: /goes-19/ })).toBeInTheDocument();
    expect(screen.getByText(/does not say which parts are missing/)).toBeInTheDocument();
  });

  it('give only the received count when the expected count is not known, never a percentage', async () => {
    await open(harness(product({ completeness: { segmentsReceived: 14, segmentsExpected: null } }), coverage({ segmentsExpected: null })));
    expect(fact('Completeness')).toHaveTextContent('14 segments received');
    expect(fact('Completeness')).not.toHaveTextContent('of');
    expect(fact('Completeness').textContent).not.toMatch(/%/);
  });

  it('state the reason a recovered file was filled and a missing-lines image, each only as the product says it', async () => {
    const filled = coverage({
      missingSegments: [],
      missingRegions: [{ x: 0, y: 10, width: 4000, height: 3, kind: 'recovered-fill' }],
      closedBy: 'complete',
    });
    await open(harness(product(), filled));
    expect(screen.getByText('Lines were lost in transmission and filled by the receiver.')).toBeInTheDocument();
  });

  it('are shown in Brazilian Portuguese', async () => {
    const h = harness(product(), coverage());
    const { user } = await open(h, 'pt-BR');
    const legend = screen.getByRole('group', { name: 'Áreas não recebidas' });
    expect(legend).toHaveTextContent('Não recebido');
    expect(legend).toHaveTextContent('1 área não recebida (500 linhas)');
    expect(fact('Completude')).toHaveTextContent('14 de 16 segmentos');
    await user.click(screen.getByRole('button', { name: 'Ocultar padrão' }));
    expect(screen.getByRole('button', { name: 'Mostrar padrão' })).toBeInTheDocument();
  });

  it('have no accessibility violation that the automated rules find', async () => {
    const { container } = await open(harness(product(), coverage()));
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('an image in reception', () => {
  it('is refreshed on the notice of its product at a limited rate, keeping the zoom, and ends as it was received', async () => {
    const h = harness(product({ status: 'in_progress', completeness: { segmentsReceived: 6, segmentsExpected: 16 } }), coverage({ status: 'in_progress', segmentsReceived: 6 }));
    const { user } = await open(h);
    expect(screen.getByText('Image being received')).toBeInTheDocument();
    expect(fact('Completeness')).toHaveTextContent('6 of 16 segments');
    expect(screen.getByText('Updating while the image is received.')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    const zoom = percent();
    expect(h.getProduct).toHaveBeenCalledTimes(1);

    // A notice about another product changes nothing.
    h.notify({ event: 'updated', id: 'cd'.repeat(16) });
    h.notify({ event: 'reindexed', id: null });
    await settle();
    expect(h.getProduct).toHaveBeenCalledTimes(1);

    // The first notice refreshes the product, its coverage and the picture; the second one, at once, waits.
    h.now.product = product({ status: 'in_progress', completeness: { segmentsReceived: 9, segmentsExpected: 16 } });
    h.now.coverage = coverage({ status: 'in_progress', segmentsReceived: 9, missingRegions: [{ x: 0, y: 1500, width: 4000, height: 300, kind: 'missing' }] });
    const fetches = h.fetcher.mock.calls.length;
    h.notify({ event: 'updated', id: ID });
    await settle();
    expect(h.getProduct).toHaveBeenCalledTimes(2);
    expect(h.getCoverage).toHaveBeenCalledTimes(2);
    expect(h.fetcher.mock.calls.length).toBeGreaterThan(fetches);
    expect(fact('Completeness')).toHaveTextContent('9 of 16 segments');
    expect(overlay().querySelector('rect[data-kind]')).toHaveAttribute('y', '1500');
    // The refreshed picture bypasses the browser cache.
    expect(h.fetcher.mock.calls.at(-1)?.[1]).toMatchObject({ cache: 'reload' });
    expect(percent()).toBe(zoom);

    h.now.product = product({ status: 'complete', completeness: undefined });
    h.now.coverage = coverage({ status: 'complete', missingRegions: [], missingSegments: [], segmentsReceived: 16, closedBy: 'complete', reason: null });
    h.notify({ event: 'updated', id: ID });
    await settle();
    expect(h.getProduct).toHaveBeenCalledTimes(2);
    await waitFor(() => {
      expect(h.getProduct).toHaveBeenCalledTimes(3);
    }, { timeout: LIVE_REFRESH_MS + 2_000 });
    await settle();
    expect(within(fact('Reception status')).getByText('Complete')).toBeInTheDocument();
    expect(document.querySelector('.missing-areas')).toBeNull();
    expect(screen.queryByText('Image being received')).not.toBeInTheDocument();
    expect(percent()).toBe(zoom);
  }, 15_000);

  it('stops listening when the viewer is left', async () => {
    const h = harness(product({ status: 'in_progress' }), coverage({ status: 'in_progress' }));
    const { unmount } = await open(h);
    expect(h.unsubscribed()).toBe(false);
    unmount();
    expect(h.unsubscribed()).toBe(true);
  });

  it('can end incomplete, with the areas marked', async () => {
    const h = harness(product({ status: 'in_progress' }), coverage({ status: 'in_progress' }));
    await open(h);
    h.now.product = product({ status: 'incomplete' });
    h.now.coverage = coverage();
    h.notify({ event: 'updated', id: ID });
    await settle();
    await settle();
    expect(within(fact('Reception status')).getByText('Incomplete')).toBeInTheDocument();
    expect(screen.getByText('Incomplete image')).toBeInTheDocument();
    expect(overlay()).toBeInTheDocument();
  });
});

describe('the gallery card of an image that is not complete', () => {
  const card = (item: ProductDetail, language?: 'pt-BR') =>
    render(
      <TestProviders language={language}>
        <MemoryRouter>
          <ul>
            <ThumbnailCard product={item} to="/image-viewer" />
          </ul>
        </MemoryRouter>
      </TestProviders>,
    );

  it('shows the status and the real counts of segments, or says the count is not available', () => {
    const { unmount } = card(product());
    expect(screen.getByText('Incomplete')).toBeInTheDocument();
    expect(screen.getByText('14 of 16 segments')).toBeInTheDocument();
    unmount();
    const nothing: ProductCompleteness = { segmentsReceived: null, segmentsExpected: null };
    const second = card(product({ completeness: nothing }));
    expect(screen.getByText('Segment count not available')).toBeInTheDocument();
    second.unmount();
    card(product({ status: 'complete', completeness: undefined }));
    expect(screen.getByText('Complete')).toBeInTheDocument();
    expect(screen.queryByText(/segments/)).not.toBeInTheDocument();
  });

  it('shows the placeholder, with the badge, while the thumbnail has no data to show', () => {
    card(product({ status: 'in_progress', completeness: { segmentsReceived: 1, segmentsExpected: 16 } }));
    expect(screen.getByText('In progress')).toBeInTheDocument();
    expect(screen.getByText('1 of 16 segments')).toBeInTheDocument();
    expect(document.querySelector('.thumb-box')).not.toBeNull();
  });

  it('is in Brazilian Portuguese', () => {
    card(product(), 'pt-BR');
    expect(screen.getByText('14 de 16 segmentos')).toBeInTheDocument();
  });
});
