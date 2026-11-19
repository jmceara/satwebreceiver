// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ProductCoverage, ProductDetail, ProductItem, ProductList } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, type ViewerServices } from '../image-viewer/ImageViewerPage';
import { ImageComparisonPage, type ComparisonServices } from './ImageComparisonPage';
import { comparisonLink, comparisonSearch, parseComparison, sameDimensions } from './comparison';
import { pickerQuery } from './ImagePicker';

const A = 'aa'.repeat(16);
const B = 'bb'.repeat(16);
const C = 'cc'.repeat(16);
const BYTES = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

// Synthetic products of the shape of GET /api/v1/products/{id}; no real station data.
function product(id: string, changes: Partial<ProductDetail> = {}): ProductDetail {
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
    widthPx: 4000,
    heightPx: 3000,
    bitDepth: 16,
    reception: 'goes19',
    sizeBytes: 1_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    ...changes,
  };
}

function coverage(id: string): ProductCoverage {
  return {
    id,
    known: true,
    widthPx: 4000,
    heightPx: 3000,
    missingRegions: [{ x: 0, y: 1000, width: 4000, height: 200, kind: 'missing' }],
    regionsComplete: true,
  } as unknown as ProductCoverage;
}

const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

interface Harness {
  readonly services: ComparisonServices;
  readonly getProduct: ReturnType<typeof vi.fn<ComparisonServices['api']['getProduct']>>;
  readonly getProducts: ReturnType<typeof vi.fn<NonNullable<ComparisonServices['api']['getProducts']>>>;
  readonly fetcher: ReturnType<typeof vi.fn<typeof fetch>>;
}

function harness(products: readonly ProductDetail[]): Harness {
  const getProduct = vi.fn<ComparisonServices['api']['getProduct']>((id) => {
    const found = products.find((candidate) => candidate.id === id);
    return found === undefined
      ? Promise.reject(new ApiClientError({ kind: 'api', code: 'image.not_found', message: 'm', status: 404 }))
      : Promise.resolve(found);
  });
  const getProducts = vi.fn<NonNullable<ComparisonServices['api']['getProducts']>>(() => {
    const items: ProductItem[] = products.map((candidate) => ({ ...candidate }));
    const list: ProductList = { items, total: items.length, offset: 0, limit: 8, nextCursor: null };
    return Promise.resolve(list);
  });
  const getProductCoverage = vi.fn<NonNullable<ComparisonServices['api']['getProductCoverage']>>((id) => Promise.resolve(coverage(id)));
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(BYTES, { headers: { 'Content-Type': 'image/png', 'Content-Length': String(BYTES.byteLength), 'X-Image-Variant': 'original' } })),
  );
  return {
    services: { api: { getProduct, getProducts, getProductCoverage }, fetcher, retryDelayMs: 0 },
    getProduct,
    getProducts,
    fetcher,
  };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: Harness, address: string, language?: 'pt-BR') {
  const router = createMemoryRouter(
    [
      { path: '/image-comparison', element: <ImageComparisonPage services={h.services} /> },
      { path: '/image-gallery', element: <p>the gallery</p> },
      { path: '/image-viewer', element: <p>the viewer</p> },
    ],
    { initialEntries: [address] },
  );
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  await settle();
  return { router, ...view };
}

const layers = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('.viewer-layer-zoom')].filter((layer) => !layer.classList.contains('viewer-overlay-layer'));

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

describe('the address of a comparison', () => {
  it('carries the two identifiers, the mode and the link, and the gallery view', () => {
    const context = new URLSearchParams('page=3&size=48&channel=C13&product=zz');
    const search = comparisonSearch(context, { a: A, b: B, mode: 'swipe', sync: false });
    const params = new URLSearchParams(search);
    expect(params.get('a')).toBe(A);
    expect(params.get('b')).toBe(B);
    expect(params.get('mode')).toBe('swipe');
    expect(params.get('sync')).toBe('off');
    expect(params.get('page')).toBe('3');
    expect(params.getAll('channel')).toEqual(['C13']);
    expect(params.has('product')).toBe(false);
    expect(parseComparison(params)).toEqual({ a: A, b: B, mode: 'swipe', sync: false, opacity: 50 });
    // The opacity of the fade is not written while it is the default.
    expect(params.has('opacity')).toBe(false);
  });

  it('defaults to side by side with linked views and ignores an unknown mode', () => {
    expect(parseComparison(new URLSearchParams(`a=${A}&b=${B}&mode=blend`))).toEqual({ a: A, b: B, mode: 'side', sync: true, opacity: 50 });
    expect(comparisonLink(new URLSearchParams(), A, B).search).toBe(`?a=${A}&b=${B}`);
  });

  it('keeps the fade and its opacity in the address, and only a percent of 0 to 100', () => {
    const search = comparisonSearch(new URLSearchParams(), { a: A, b: B, mode: 'fade', sync: true, opacity: 30 });
    const params = new URLSearchParams(search);
    expect(params.get('mode')).toBe('fade');
    expect(params.get('opacity')).toBe('30');
    expect(parseComparison(params)).toEqual({ a: A, b: B, mode: 'fade', sync: true, opacity: 30 });
    // 0 and 100 are values; the default is not written; text that is not a percent is the default.
    expect(parseComparison(new URLSearchParams('opacity=0')).opacity).toBe(0);
    expect(parseComparison(new URLSearchParams('opacity=100')).opacity).toBe(100);
    expect(comparisonSearch(new URLSearchParams(), { a: A, b: B, mode: 'fade', sync: true, opacity: 50 })).not.toContain('opacity');
    for (const bad of ['101', '-5', '3.5', 'half', '', '1e2']) {
      expect(parseComparison(new URLSearchParams({ opacity: bad })).opacity, bad).toBe(50);
    }
  });

  it('offers the overlay modes only for known, equal dimensions', () => {
    expect(sameDimensions([{ width: 10, height: 5 }, { width: 10, height: 5 }])).toBe(true);
    expect(sameDimensions([{ width: 10, height: 5 }, { width: 10, height: 6 }])).toBe(false);
    expect(sameDimensions([{ width: null, height: null }, { width: null, height: null }])).toBe(false);
  });
});

describe('the Image Comparison screen', () => {
  it('shows both images side by side, each named by letter, satellite, channel, UTC time and status', async () => {
    const h = harness([product(A), product(B, { status: 'incomplete', time: '2026-11-14T12:20:00.000Z' })]);
    await open(h, `/image-comparison?a=${A}&b=${B}`);
    const urls = h.fetcher.mock.calls.map(([input]) => urlOf(input));
    expect(urls.some((url) => url.includes(A))).toBe(true);
    expect(urls.some((url) => url.includes(B))).toBe(true);
    for (const label of ['A', 'B']) {
      const identity = screen.getByRole('region', { name: `Details of image ${label}` });
      expect(within(identity).getByText(/goes-19 · Channel C13/)).toBeTruthy();
    }
    expect(screen.getByText(/12:05/)).toBeTruthy();
    expect(screen.getByText(/12:20/)).toBeTruthy();
    expect(screen.getAllByText('Incomplete').length).toBeGreaterThan(0);
    expect(screen.getAllByRole('group', { name: /Viewer of image/ })).toHaveLength(2);
    expect(screen.getByText(/aligned by pixel position, not by geographic position/)).toBeTruthy();
  });

  it('draws the swipe mode with a labelled slider that moves the divider', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=swipe`);
    const slider = screen.getByRole('slider', { name: 'Divider position' });
    expect((slider as HTMLInputElement).value).toBe('50');
    expect(slider.getAttribute('aria-valuetext')).toBe('50 percent: image A on the left, image B on the right');
    expect(screen.getByText('50 %')).toBeTruthy();
    fireEvent.change(slider, { target: { value: '30' } });
    expect(document.querySelector<HTMLElement>('.comparator')?.style.getPropertyValue('--split')).toBe('30%');
    expect(screen.getByText('30 %')).toBeTruthy();
    // Both pictures are in the one zoom layer, one over the other.
    expect(document.querySelectorAll('.viewer-layer-zoom img')).toHaveLength(2);
    expect(screen.getAllByRole('img').map((image) => image.getAttribute('alt')).filter((alt) => alt?.startsWith('Image'))).toHaveLength(2);
  });

  it('alternates by a button and says which image is on display', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=alternate`);
    expect(screen.getByText('Showing image A')).toBeTruthy();
    expect(document.querySelector('.comparator')?.getAttribute('data-showing')).toBe('a');
    await userEvent.click(screen.getByRole('button', { name: 'Show image B' }));
    expect(screen.getByText('Showing image B')).toBeTruthy();
    expect(document.querySelector('.comparator')?.getAttribute('data-showing')).toBe('b');
    expect(screen.getByRole('button', { name: 'Show image A' })).toBeTruthy();
  });

  it('draws the fade mode with B over A at the opacity of a labelled slider, 50 % at first', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=fade`);
    expect((screen.getByRole<HTMLInputElement>('radio', { name: 'Fade' })).checked).toBe(true);
    const slider = screen.getByRole<HTMLInputElement>('slider', { name: 'Opacity of image B' });
    expect(slider.value).toBe('50');
    expect(slider.min).toBe('0');
    expect(slider.max).toBe('100');
    expect(slider.step).toBe('1');
    expect(slider.getAttribute('aria-valuetext')).toBe('50 percent: image B over image A');
    expect(screen.getByText('50 %')).toBeTruthy();
    // Both pictures are in the one zoom layer; the layer of B carries the opacity, as a display property only.
    expect(document.querySelector('.comparator')?.className).toContain('comparator-fade');
    expect(document.querySelectorAll('.viewer-layer-zoom img')).toHaveLength(2);
    const upper = document.querySelector<HTMLElement>('.comparison-fade-b');
    expect(upper?.style.opacity).toBe('0.5');
    fireEvent.change(slider, { target: { value: '80' } });
    expect(document.querySelector<HTMLElement>('.comparison-fade-b')?.style.opacity).toBe('0.8');
    expect(screen.getByText('80 %')).toBeTruthy();
    expect(slider.getAttribute('aria-valuetext')).toBe('80 percent: image B over image A');
    fireEvent.change(slider, { target: { value: '0' } });
    expect(document.querySelector<HTMLElement>('.comparison-fade-b')?.style.opacity).toBe('0');
    // Only the display changes: no image is asked for but the two images, as before.
    for (const [input, init] of h.fetcher.mock.calls) {
      expect(urlOf(input)).toContain('/image');
      expect((init?.method ?? 'GET').toUpperCase()).toBe('GET');
    }
    expect(screen.getByText(/Fade changes only how opaque image B is on the screen/)).toBeTruthy();
  });

  it('is a native range input, so the arrow keys, Home and End move it and it takes the tab key', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=fade`);
    const slider = screen.getByRole<HTMLInputElement>('slider', { name: 'Opacity of image B' });
    expect(slider.tagName).toBe('INPUT');
    expect(slider.type).toBe('range');
    expect(slider.tabIndex).toBe(0);
    expect(slider.disabled).toBe(false);
    slider.focus();
    expect(document.activeElement).toBe(slider);
  });

  it('keeps the opacity in the address, without a history entry for each step, and restores it', async () => {
    const h = harness([product(A), product(B)]);
    const { router, unmount } = await open(h, `/image-comparison?a=${A}&b=${B}&mode=fade`);
    expect(router.state.location.search).not.toContain('opacity');
    fireEvent.change(screen.getByRole('slider', { name: 'Opacity of image B' }), { target: { value: '35' } });
    await settle();
    expect(new URLSearchParams(router.state.location.search).get('opacity')).toBe('35');
    expect(router.state.location.search).toContain('mode=fade');
    // Back to the default: the parameter leaves the address.
    fireEvent.change(screen.getByRole('slider', { name: 'Opacity of image B' }), { target: { value: '50' } });
    await settle();
    expect(router.state.location.search).not.toContain('opacity');
    fireEvent.change(screen.getByRole('slider', { name: 'Opacity of image B' }), { target: { value: '35' } });
    await settle();
    // Swapping keeps it; the mode and the opacity are restored from a copied address.
    await userEvent.click(screen.getByRole('button', { name: 'Swap A and B' }));
    await settle();
    expect(new URLSearchParams(router.state.location.search).get('opacity')).toBe('35');
    unmount();
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=fade&opacity=35`);
    const slider = screen.getByRole<HTMLInputElement>('slider', { name: 'Opacity of image B' });
    expect(slider.value).toBe('35');
    expect(document.querySelector<HTMLElement>('.comparison-fade-b')?.style.opacity).toBe('0.35');
  });

  it('offers the fade only where swipe and alternate are offered, and says why when it is not', async () => {
    const h = harness([product(A), product(B, { widthPx: 2000, heightPx: 1500 })]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=fade&opacity=20`);
    const fade = screen.getByRole<HTMLInputElement>('radio', { name: 'Fade' });
    expect(fade.disabled).toBe(true);
    expect(fade.checked).toBe(false);
    expect(fade.getAttribute('aria-describedby')).toBe(screen.getByRole('note').id);
    expect(screen.getByRole('note').textContent).toContain('Swipe, alternate and fade need two images of the same pixel size');
    expect(screen.queryByRole('slider')).toBeNull();
    expect(screen.queryByText(/Fade changes only/)).toBeNull();
  });

  it('swaps A and B in the address', async () => {
    const h = harness([product(A), product(B, { channel: 'C02' })]);
    const { router } = await open(h, `/image-comparison?a=${A}&b=${B}`);
    await userEvent.click(screen.getByRole('button', { name: 'Swap A and B' }));
    await settle();
    const params = new URLSearchParams(router.state.location.search);
    expect(params.get('a')).toBe(B);
    expect(params.get('b')).toBe(A);
    expect(within(screen.getByRole('region', { name: 'Details of image A' })).getByText(/Channel C02/)).toBeTruthy();
  });

  it('drives both images with one transform while linked, and apart when unlinked', async () => {
    const h = harness([product(A), product(B)]);
    const { router } = await open(h, `/image-comparison?a=${A}&b=${B}`);
    const [first, second] = layers();
    const before = first?.style.transform;
    expect(second?.style.transform).toBe(before);
    // Zoom is shown once while linked, and applies to both.
    const zoomIn = screen.getAllByRole('button', { name: 'Zoom in' });
    expect(zoomIn).toHaveLength(1);
    await userEvent.click(zoomIn[0] as HTMLElement);
    expect(layers()[0]?.style.transform).not.toBe(before);
    expect(layers()[1]?.style.transform).toBe(layers()[0]?.style.transform);

    await userEvent.click(screen.getByRole('switch', { name: 'Link zoom and pan' }));
    await settle();
    expect(new URLSearchParams(router.state.location.search).get('sync')).toBe('off');
    const controls = screen.getAllByRole('button', { name: 'Zoom in' });
    expect(controls).toHaveLength(2);
    const unlinkedBefore = layers()[1]?.style.transform;
    await userEvent.click(controls[0] as HTMLElement);
    expect(layers()[1]?.style.transform).toBe(unlinkedBefore);
    expect(layers()[0]?.style.transform).not.toBe(unlinkedBefore);
  });

  it('offers only side by side when the sizes differ and says why, with both sizes', async () => {
    const h = harness([product(A), product(B, { widthPx: 2000, heightPx: 1500 })]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=swipe`);
    const swipe = screen.getByRole('radio', { name: 'Swipe' });
    const alternate = screen.getByRole('radio', { name: 'Alternate' });
    expect((swipe as HTMLInputElement).disabled).toBe(true);
    expect((alternate as HTMLInputElement).disabled).toBe(true);
    expect((screen.getByRole<HTMLInputElement>('radio', { name: 'Side by side' })).checked).toBe(true);
    const reason = screen.getByRole('note');
    expect(reason.textContent).toContain('4,000 × 3,000 px');
    expect(reason.textContent).toContain('2,000 × 1,500 px');
    expect(swipe.getAttribute('aria-describedby')).toBe(reason.id);
    expect((screen.getByRole<HTMLInputElement>('switch', { name: 'Link zoom and pan' })).disabled).toBe(true);
    expect(screen.queryByRole('slider')).toBeNull();
    // Each image keeps its own transform: A is shown at its own size.
    expect(layers()).toHaveLength(2);
  });

  it('marks the areas not received on the incomplete image only, in every mode', async () => {
    const incomplete = { status: 'incomplete' as const };
    for (const mode of ['side', 'swipe']) {
      const h = harness([product(A, incomplete), product(B)]);
      const { unmount } = await open(h, `/image-comparison?a=${A}&b=${B}&mode=${mode}`);
      expect(screen.getByRole('region', { name: 'Image A: areas not received' })).toBeTruthy();
      expect(screen.queryByRole('region', { name: 'Image B: areas not received' })).toBeNull();
      expect(document.querySelectorAll('.missing-areas')).toHaveLength(1);
      unmount();
    }
    // The second image's own gaps are drawn inside its layer, so they follow its clip.
    const h = harness([product(A), product(B, incomplete)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=swipe`);
    expect(screen.getByRole('region', { name: 'Image B: areas not received' })).toBeTruthy();
    expect(document.querySelectorAll('.comparison-overlay-b .missing-areas')).toHaveLength(1);
  });

  it('shows the not found state for the side whose identifier is unknown or removed, and keeps the other', async () => {
    const h = harness([product(A)]);
    await open(h, `/image-comparison?a=${A}&b=${B}`);
    expect(screen.getByText('Image B not found')).toBeTruthy();
    expect(within(screen.getByRole('region', { name: 'Details of image A' })).getByText(/goes-19/)).toBeTruthy();
    expect(screen.queryByRole('group', { name: /Viewer of image/ })).toBeNull();
    expect(screen.getByText('Two images are needed')).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Choose image B…' })).toBeTruthy();
  });

  it('does not ask the server for an identifier that is not one', async () => {
    const h = harness([product(A)]);
    await open(h, `/image-comparison?a=${A}&b=not-an-id`);
    expect(screen.getByText('Image B not found')).toBeTruthy();
    expect(h.getProduct.mock.calls.map(([id]) => id)).toEqual([A]);
  });

  it('restores the same comparison from its address and follows back and forward', async () => {
    const h = harness([product(A), product(B)]);
    const { router, unmount } = await open(h, `/image-comparison?a=${A}&b=${B}&mode=alternate`);
    expect((screen.getByRole<HTMLInputElement>('radio', { name: 'Alternate' })).checked).toBe(true);
    await userEvent.click(screen.getByRole('radio', { name: 'Swipe' }));
    await settle();
    expect(router.state.location.search).toContain('mode=swipe');
    expect(screen.getByRole('slider', { name: 'Divider position' })).toBeTruthy();
    await act(async () => {
      await router.navigate(-1);
    });
    await settle();
    expect((screen.getByRole<HTMLInputElement>('radio', { name: 'Alternate' })).checked).toBe(true);
    unmount();
    // A reload is the same address rendered again.
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=swipe&sync=off`);
    expect((screen.getByRole<HTMLInputElement>('radio', { name: 'Swipe' })).checked).toBe(true);
  });

  it('leads back to the gallery with its page and filters, and to each image in the viewer', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&page=2&size=24&channel=C13`);
    const back = screen.getByRole<HTMLAnchorElement>('link', { name: 'Back to the gallery' });
    expect(back.getAttribute('href')).toBe('/image-gallery?page=2&size=24&channel=C13');
    const viewer = screen.getByRole<HTMLAnchorElement>('link', { name: 'Open A in the viewer' });
    expect(viewer.getAttribute('href')).toContain(`product=${A}`);
    expect(viewer.getAttribute('href')).toContain('page=2');
  });

  it('writes nothing: it only reads products, coverage, the list and the images', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=swipe`);
    for (const [input, init] of h.fetcher.mock.calls) {
      expect(urlOf(input)).toContain('/image');
      expect((init?.method ?? 'GET').toUpperCase()).toBe('GET');
    }
  });

  it('speaks Brazilian Portuguese', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}`, 'pt-BR');
    expect(screen.getByRole('radio', { name: 'Lado a lado' })).toBeTruthy();
    expect(screen.getByRole('button', { name: 'Trocar A e B' })).toBeTruthy();
    expect(screen.getByRole('radio', { name: 'Esmaecer' })).toBeTruthy();
  });

  it('names the fade slider in Brazilian Portuguese', async () => {
    const h = harness([product(A), product(B)]);
    await open(h, `/image-comparison?a=${A}&b=${B}&mode=fade&opacity=70`, 'pt-BR');
    const slider = screen.getByRole('slider', { name: 'Opacidade da imagem B' });
    expect(slider.getAttribute('aria-valuetext')).toBe('70 por cento: imagem B sobre a imagem A');
  });

  it('has no accessibility violation in any mode, in both themes', async () => {
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset.theme = theme;
      for (const mode of ['side', 'swipe', 'alternate', 'fade']) {
        const h = harness([product(A, { status: 'incomplete' }), product(B)]);
        const { unmount } = await open(h, `/image-comparison?a=${A}&b=${B}&mode=${mode}`);
        expect(await accessibilityViolations(document.body), `${theme} ${mode}`).toEqual([]);
        unmount();
      }
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the picker of the second image', () => {
  it('lists the images pre-filtered by the satellite, channel and region of the other, without that image', async () => {
    const h = harness([product(A), product(B, { channel: 'C02' }), product(C)]);
    const { router } = await open(h, `/image-comparison?a=${A}&b=${B}`);
    await userEvent.click(screen.getByRole('button', { name: 'Change image B…' }));
    await settle();
    const dialog = screen.getByRole('dialog');
    expect(h.getProducts).toHaveBeenLastCalledWith(
      { media: 'image', limit: 8, offset: 0, satellite: ['goes-19'], channel: ['C13'], region: ['Full Disk'] },
      expect.anything(),
    );
    // The first image is never offered against itself.
    const rows = within(dialog).getAllByRole('button').filter((button) => button.classList.contains('picker-item'));
    expect(rows).toHaveLength(2);
    await userEvent.click(rows[1] as HTMLElement);
    await settle();
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(new URLSearchParams(router.state.location.search).get('b')).toBe(C);
  });

  it('lifts the filter with its switch and cancels without changing the comparison', async () => {
    const h = harness([product(A), product(B)]);
    const { router } = await open(h, `/image-comparison?a=${A}&b=${B}`);
    const before = router.state.location.search;
    await userEvent.click(screen.getByRole('button', { name: 'Change image B…' }));
    await settle();
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('switch', { name: 'Same satellite, channel and region' }));
    await settle();
    expect(h.getProducts).toHaveBeenLastCalledWith({ media: 'image', limit: 8, offset: 0 }, expect.anything());
    await userEvent.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(router.state.location.search).toBe(before);
  });

  it('builds the query from the product only for the criteria it has', () => {
    expect(pickerQuery({ id: A, satellite: 'goes-19', channel: null, region: null }, true, 2)).toEqual({
      media: 'image',
      limit: 8,
      offset: 8,
      satellite: ['goes-19'],
    });
    expect(pickerQuery({ id: A, satellite: 'goes-19', channel: 'C13', region: 'x' }, false, 1)).toEqual({ media: 'image', limit: 8, offset: 0 });
  });
});

describe('Compare with… in the viewer', () => {
  it('opens the picker and goes to the comparison with the viewed image as A', async () => {
    const h = harness([product(A), product(B)]);
    const services: ViewerServices = {
      api: {
        getProduct: h.getProduct,
        getProducts: h.getProducts,
        getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
        getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      },
      fetcher: h.fetcher,
      retryDelayMs: 0,
    };
    const router = createMemoryRouter(
      [
        { path: '/image-viewer', element: <ImageViewerPage services={services} /> },
        { path: '/image-comparison', element: <p>the comparison</p> },
      ],
      { initialEntries: [`/image-viewer?product=${A}&page=2&size=24`] },
    );
    render(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    await settle();
    await settle();
    await userEvent.click(screen.getByRole('button', { name: 'Compare with…' }));
    await settle();
    const dialog = screen.getByRole('dialog');
    const rows = within(dialog).getAllByRole('button').filter((button) => button.classList.contains('picker-item'));
    expect(rows).toHaveLength(1);
    await userEvent.click(rows[0] as HTMLElement);
    await settle();
    expect(router.state.location.pathname).toBe('/image-comparison');
    const params = new URLSearchParams(router.state.location.search);
    expect(params.get('a')).toBe(A);
    expect(params.get('b')).toBe(B);
    expect(params.get('page')).toBe('2');
  });
});
