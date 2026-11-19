// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ChainStep, EnhancementVersion, LegendAnswer } from '../../api/enhancement';
import type { ProductDetail } from '../../api/types';
import { TestProviders } from '../../test/providers';
import { ImageViewerPage, type ViewerServices } from './ImageViewerPage';

const ORIGINAL = 'cd'.repeat(16);
const VERSION = 'ab'.repeat(16);
const BAND = 'ef'.repeat(16);

const GRADIENT: ChainStep = { id: 'gradient', parameters: { preset: 'goestools-ir' } };

const ANSWER: LegendAnswer = {
  colour: true,
  facts: { satellite: 'goes-19', product: 'image-abi', region: 'Full Disk', time: '2026-11-19 12:00 UTC', channel: 'C13' },
  legend: {
    unit: 'K',
    kelvin: true,
    stops: [
      { position: 0, color: '#ffffff', alpha: 255 },
      { position: 1, color: '#000000', alpha: 255 },
    ],
    ticks: [
      { text: '200', celsius: '-73', position: 0.2, hardStep: false },
      { text: '238', celsius: '-35', position: 0.4, hardStep: true },
    ],
  },
};

function product(changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id: VERSION,
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'enhanced',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-19T12:00:00.000Z',
    timeFromReception: false,
    widthPx: 600,
    heightPx: 400,
    bitDepth: 8,
    reception: 'goes19',
    sizeBytes: 1000,
    indexedAt: '2026-11-19T12:30:00.000Z',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    plugin: 'goes-hrit',
    derivedFrom: ORIGINAL,
    ...changes,
  };
}

function version(id: string, chain: readonly ChainStep[] | null, channels: 1 | 3 = 3): EnhancementVersion {
  return {
    id,
    kind: 'enhanced',
    widthPx: 600,
    heightPx: 400,
    bitDepth: 8,
    channels,
    sizeBytes: 1000,
    createdAt: '2026-11-19T12:30:00Z',
    fileName: 'x.png',
    checksum: 'c'.repeat(64),
    checksumAlgorithm: 'sha256',
    chain,
    digest: 'abcd1234',
    available: true,
  };
}

const IMAGE = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3]);
const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

interface Options {
  readonly versions?: readonly EnhancementVersion[];
  readonly legend?: LegendAnswer | Error;
  readonly save?: () => Promise<{ created: boolean; version: EnhancementVersion }>;
  readonly found?: ProductDetail;
}

function harness(options: Options = {}) {
  const getLegend = vi.fn<NonNullable<ViewerServices['api']['getLegend']>>(() =>
    options.legend instanceof Error ? Promise.reject(options.legend) : Promise.resolve(options.legend ?? ANSWER),
  );
  const saveEnhancement = vi.fn<NonNullable<ViewerServices['api']['saveEnhancement']>>(
    options.save ?? (() => Promise.resolve({ created: true, version: version(BAND, [GRADIENT, { id: 'annotate', parameters: {} }]) })),
  );
  const startDownload = vi.fn<(url: string) => void>();
  const found = options.found ?? product();
  const services: ViewerServices = {
    api: {
      getProduct: () => Promise.resolve(found),
      getProductNeighbors: () => Promise.resolve({ previous: null, next: null, position: 1, total: 1 }),
      getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      getEnhancements: () => Promise.resolve({ items: [...(options.versions ?? [version(VERSION, [GRADIENT])])], maxVersions: 100 }),
      getLegend,
      saveEnhancement,
    },
    startDownload,
    fetcher: vi.fn<typeof fetch>(() => Promise.resolve(new Response(IMAGE, { headers: { 'Content-Type': 'image/png', 'Content-Length': String(IMAGE.byteLength) } }))),
    retryDelayMs: 0,
  };
  return { services, getLegend, saveEnhancement, startDownload };
}

async function open(h: ReturnType<typeof harness>, language?: 'pt-BR') {
  const router = createMemoryRouter(
    [
      { path: '/image-viewer', element: <ImageViewerPage services={h.services} /> },
      { path: '/image-gallery', element: <p>the gallery</p> },
    ],
    { initialEntries: [`/image-viewer?product=${VERSION}`] },
  );
  render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
}

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
});

afterEach(() => {
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the colour legend in the viewer (task 248)', () => {
  it('shows the temperature scale of a colour version, asked for the chain that made it on its original', async () => {
    const h = harness();
    await open(h);
    expect(h.getLegend).toHaveBeenCalledTimes(1);
    expect(h.getLegend.mock.calls[0]?.slice(0, 3)).toEqual([ORIGINAL, [GRADIENT], 5]);
    expect(screen.getByRole('figure', { name: 'Colour legend' })).toBeInTheDocument();
    expect(screen.getByText('238 K (-35 °C)')).toBeInTheDocument();
    expect(screen.getByText('goes-19 · image-abi · Full Disk · 2026-11-19 12:00 UTC')).toBeInTheDocument();
  });

  it('hides and shows the legend with a toggle that says its state', async () => {
    const user = userEvent.setup();
    await open(harness());
    const toggle = screen.getByRole('button', { name: 'Legend' });
    expect(toggle).toHaveAttribute('aria-pressed', 'true');
    await user.click(toggle);
    expect(toggle).toHaveAttribute('aria-pressed', 'false');
    expect(screen.queryByRole('figure', { name: 'Colour legend' })).toBeNull();
    await user.click(toggle);
    expect(screen.getByRole('figure', { name: 'Colour legend' })).toBeInTheDocument();
  });

  it('is in Brazilian Portuguese', async () => {
    await open(harness(), 'pt-BR');
    expect(screen.getByRole('figure', { name: 'Legenda de cores' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Baixar com legenda' })).toBeInTheDocument();
  });

  it('downloads the picture with the legend: the chain plus the band is stored, then downloaded', async () => {
    const user = userEvent.setup();
    const h = harness();
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Download with legend' }));
    await settle();
    expect(h.saveEnhancement).toHaveBeenCalledTimes(1);
    const [id, chain] = h.saveEnhancement.mock.calls[0] ?? [];
    expect(id).toBe(ORIGINAL);
    expect(chain).toEqual([GRADIENT, { id: 'annotate', parameters: { position: 'bottom', legend: true, caption: true, language: 'en' } }]);
    expect(h.startDownload).toHaveBeenCalledWith(`/api/v1/products/${ORIGINAL}/exports/${BAND}/download`);
  });

  it('says so when the picture with the legend could not be made, and downloads nothing', async () => {
    const user = userEvent.setup();
    const h = harness({ save: () => Promise.reject(new Error('busy')) });
    await open(h);
    await user.click(screen.getByRole('button', { name: 'Download with legend' }));
    await settle();
    expect(screen.getByText('The picture with the legend could not be made. Try again.')).toBeInTheDocument();
    expect(h.startDownload).not.toHaveBeenCalled();
  });

  it('shows no legend, and offers no download, for a grayscale version', async () => {
    const h = harness({ versions: [version(VERSION, [{ id: 'invert', parameters: {} }], 1)] });
    await open(h);
    expect(h.getLegend).not.toHaveBeenCalled();
    expect(screen.queryByRole('figure', { name: 'Colour legend' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Download with legend' })).toBeNull();
  });

  it('shows no legend over a version that already has the band burned in', async () => {
    const h = harness({
      found: product({ id: BAND }),
      versions: [version(BAND, [GRADIENT, { id: 'annotate', parameters: {} }])],
    });
    await open(h);
    expect(h.getLegend).not.toHaveBeenCalled();
    expect(screen.queryByRole('figure', { name: 'Colour legend' })).toBeNull();
  });

  it('shows no legend, never an invented one, when the server cannot give it', async () => {
    const h = harness({ legend: new Error('no') });
    await open(h);
    expect(screen.queryByRole('figure', { name: 'Colour legend' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Legend' })).toBeNull();
  });

  it('gives a false-colour table with no scale the caption and the note only', async () => {
    await open(harness({ legend: { ...ANSWER, legend: null } }));
    expect(screen.getByText('Visual enhancement: the colours do not stand for a measured scale.')).toBeInTheDocument();
    expect(screen.queryByRole('list', { name: /Colour scale/ })).toBeNull();
  });
});
