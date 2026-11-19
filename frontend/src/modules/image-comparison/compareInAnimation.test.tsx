// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type {
  AnimationCapabilities,
  AnimationCompositionRequest,
  LatestProduct,
  ProductDetail,
  SeriesFrame,
  SeriesQuery,
} from '../../api/types';
import { COMPOSITION_CAPABILITIES } from '../../test/animationFixtures';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageComparisonPage, type ComparisonServices } from './ImageComparisonPage';

const A = 'aa'.repeat(16);
const B = 'bb'.repeat(16);
const OTHER = 'dd'.repeat(16);
const BYTES = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);

// Synthetic products, series and capabilities of the shape of the endpoints; no real station data.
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

const CAPABILITIES: AnimationCapabilities = {
  gif: true,
  mp4: { state: 'unsupported', reason: 'No encoder program is set.', encoder: null },
  limits: {
    fps: { min: 1, max: 30 },
    maxSide: { min: 128, max: 1920 },
    dwellLastMs: { min: 0, max: 10_000 },
    defaultFps: 6,
    defaultMaxSide: 720,
    defaultDwellLastMs: 1000,
    maxFrames: 300,
    maxExportBytes: 200 * 1024 * 1024,
  },
  composition: COMPOSITION_CAPABILITIES,
};

function frame(id: string, time: string): SeriesFrame {
  return { id, time: `2026-11-14T${time}Z`, status: 'complete' };
}

function latest(n: number, channel: string, changes: Partial<LatestProduct> = {}): LatestProduct {
  return {
    id: String(n).padStart(32, '0'),
    satellite: 'goes-19',
    productType: 'image-abi',
    channel,
    region: 'Full Disk',
    time: '2026-11-14T12:48:00.000Z',
    status: 'complete',
    width: 4000,
    height: 3000,
    ...changes,
  };
}

interface Harness {
  readonly services: ComparisonServices;
  readonly create: ReturnType<typeof vi.fn<(body: AnimationCompositionRequest) => Promise<unknown>>>;
  readonly series: ReturnType<typeof vi.fn<(query: SeriesQuery) => Promise<unknown>>>;
}

function harness(products: readonly ProductDetail[], withComposition = true): Harness {
  const getProduct = vi.fn<ComparisonServices['api']['getProduct']>((id) => {
    const found = products.find((candidate) => candidate.id === id);
    return found === undefined
      ? Promise.reject(new ApiClientError({ kind: 'api', code: 'image.not_found', message: 'm', status: 404 }))
      : Promise.resolve(found);
  });
  const create = vi.fn<(body: AnimationCompositionRequest) => Promise<unknown>>(() =>
    Promise.resolve({
      id: 'job-1',
      state: 'queued',
      format: 'png',
      framesDone: 0,
      framesTotal: 2,
      framesSkipped: 0,
      productId: null,
      error: null,
      queuedAt: '2026-11-14T13:00:00Z',
    }),
  );
  const series = vi.fn<(query: SeriesQuery) => Promise<unknown>>((query) =>
    Promise.resolve({
      frames:
        query.channel === 'C13'
          ? [frame(A, '12:05:00'), frame(OTHER, '12:15:00')]
          : [frame(B, '12:05:30'), frame('ee'.repeat(16), '12:15:30')],
      gaps: [],
      truncated: false,
    }),
  );
  const fetcher = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(BYTES, { headers: { 'Content-Type': 'image/png', 'Content-Length': String(BYTES.byteLength), 'X-Image-Variant': 'original' } })),
  );
  const api = {
    getProduct,
    ...(withComposition && {
      getAnimationCapabilities: vi.fn(() => Promise.resolve(CAPABILITIES)),
      createAnimationComposition: create as unknown as NonNullable<ComparisonServices['api']['createAnimationComposition']>,
      getAnimationExport: vi.fn(() => Promise.reject(new Error('not read in these tests'))),
      cancelAnimationExport: vi.fn(() => Promise.reject(new Error('not cancelled in these tests'))),
      getProductSeries: series as unknown as NonNullable<ComparisonServices['api']['getProductSeries']>,
      getLatestProducts: vi.fn((satellite: string) => Promise.resolve({ satellite, items: [latest(1, 'C13'), latest(2, 'C02')] })),
    }),
  };
  return { services: { api, fetcher, retryDelayMs: 0, pollMs: 2000 }, create, series };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(h: Harness, address: string) {
  const router = createMemoryRouter(
    [
      { path: '/image-comparison', element: <ImageComparisonPage services={h.services} /> },
      { path: '/image-gallery', element: <p>the gallery</p> },
      { path: '/image-viewer', element: <p>the viewer</p> },
    ],
    { initialEntries: [address] },
  );
  const view = render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  await settle();
  return { router, ...view };
}

const action = () => screen.getByRole('button', { name: 'Compare in an animation or a contact sheet' });
const kind = (name: RegExp) => screen.getByRole('radio', { name });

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
  delete document.documentElement.dataset.theme;
});

describe('Compare in an animation or a contact sheet', () => {
  it('is offered for two products of the same satellite, and opens the dialog without reading anything first', async () => {
    const h = harness([product(A), product(B, { channel: 'C02' })]);
    await open(h, `/image-comparison?a=${A}&b=${B}`);
    expect(h.series).not.toHaveBeenCalled();
    fireEvent.click(action());
    await settle();
    expect(screen.getByRole('dialog', { name: 'Compare products' })).toBeInTheDocument();
  });

  it('is not offered for products of two satellites, or by a screen that cannot make the pictures', async () => {
    const two = harness([product(A), product(B, { satellite: 'goes-18', channel: 'C02' })]);
    const view = await open(two, `/image-comparison?a=${A}&b=${B}`);
    expect(screen.queryByRole('button', { name: 'Compare in an animation or a contact sheet' })).toBeNull();
    view.unmount();
    const without = harness([product(A), product(B, { channel: 'C02' })], false);
    await open(without, `/image-comparison?a=${A}&b=${B}`);
    expect(screen.queryByRole('button', { name: 'Compare in an animation or a contact sheet' })).toBeNull();
  });

  it('takes the line of image A as the first line over its UTC day, and the line of image B as the other', async () => {
    const h = harness([product(A), product(B, { channel: 'C02' })]);
    await open(h, `/image-comparison?a=${A}&b=${B}`);
    fireEvent.click(action());
    await settle();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('First line: image-abi · Channel C13 · Full Disk')).toBeInTheDocument();
    // The frames of the line of A are read for the whole UTC day of A.
    const first = h.series.mock.calls.map(([query]) => query).find((query) => query.channel === 'C13');
    expect(first).toEqual({
      satellite: 'goes-19',
      productType: 'image-abi',
      channel: 'C13',
      region: 'Full Disk',
      from: '2026-11-14T00:00:00Z',
      to: '2026-11-15T00:00:00Z',
    });
    // The line of B is the one picked beside it.
    expect(within(dialog).getByRole('checkbox', { name: /Channel C02/ })).toBeChecked();
    expect(within(dialog).getByText(/2 of 2 frames matched, 0 gaps\./)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Make the animation' }));
    await settle();
    expect(h.create).toHaveBeenCalledWith(
      expect.objectContaining({
        kind: 'panels',
        range: { from: '2026-11-14T00:00:00Z', to: '2026-11-15T00:00:00Z' },
        layout: 'side',
        lines: [
          { satellite: 'goes-19', productType: 'image-abi', channel: 'C13', region: 'Full Disk' },
          { satellite: 'goes-19', productType: 'image-abi', channel: 'C02', region: 'Full Disk' },
        ],
      }),
    );
  });

  it('makes the contact sheet of the two images themselves', async () => {
    const h = harness([product(A), product(B, { channel: 'C02' })]);
    await open(h, `/image-comparison?a=${A}&b=${B}`);
    fireEvent.click(action());
    await settle();
    fireEvent.click(kind(/Contact sheet/));
    await settle();
    expect(screen.getByLabelText('Scan')).toHaveValue(A);
    fireEvent.click(screen.getByRole('button', { name: 'Make the contact sheet' }));
    await settle();
    expect(h.create).toHaveBeenCalledWith({ kind: 'contactSheet', productIds: [A, B], maxSide: 768, format: 'png' });
    expect(screen.getByText('Waiting for its turn')).toBeInTheDocument();
  });

  it('disables the contact sheet and says why when the two images are more than 60 seconds apart', async () => {
    const h = harness([product(A), product(B, { channel: 'C02', time: '2026-11-14T12:15:00.000Z' })]);
    await open(h, `/image-comparison?a=${A}&b=${B}`);
    fireEvent.click(action());
    await settle();
    expect(kind(/Contact sheet/)).toBeDisabled();
    expect(kind(/Contact sheet/)).toHaveAccessibleDescription(/more than 60 seconds apart/);
    expect(kind(/Side by side or in a grid/)).toBeEnabled();
  });

  it('has no accessibility violation with the dialog open, in both themes', async () => {
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset.theme = theme;
      const h = harness([product(A), product(B, { channel: 'C02' })]);
      const { unmount } = await open(h, `/image-comparison?a=${A}&b=${B}`);
      expect(await accessibilityViolations(document.body), `${theme} closed`).toEqual([]);
      fireEvent.click(action());
      await settle();
      expect(await accessibilityViolations(document.body), `${theme} open`).toEqual([]);
      unmount();
    }
  });
});
