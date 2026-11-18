// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ProductDetail } from '../../api/types';
import { COMPOSITION_ID, SOURCE_IDS, compositionVersion } from '../../test/compositionFixtures';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { DerivedNotice } from '../image-viewer/DerivedNotice';
import { ImageViewerPage, type ViewerServices } from '../image-viewer/ImageViewerPage';

const RED = SOURCE_IDS['7'];
const GREEN = SOURCE_IDS['13'];
const BLUE = SOURCE_IDS['15'];

function item(id: string, channel: string | null, changes: Partial<ProductDetail> = {}): ProductDetail {
  return {
    id,
    satellite: 'goes-19',
    channel,
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:00:00.000Z',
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

const PARENTS = [
  { role: 'red', id: RED },
  { role: 'green', id: GREEN },
  { role: 'blue', id: BLUE },
] as const;

/** A composition in the index: listed beside its red source, with all three parents in its detail. */
const composed = (changes: Partial<ProductDetail> = {}): ProductDetail =>
  item(COMPOSITION_ID, null, { productType: 'enhanced', bitDepth: 8, derivedFrom: RED, derivedFromAll: PARENTS, ...changes });

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

const channelOf: Record<string, string> = { [RED]: '7', [GREEN]: '13', [BLUE]: '15' };

function services(found: ProductDetail) {
  const getProduct = vi.fn<ViewerServices['api']['getProduct']>((id) => {
    if (id === COMPOSITION_ID) return Promise.resolve(found);
    const channel = channelOf[id];
    if (channel !== undefined) return Promise.resolve(item(id, channel));
    return Promise.reject(new ApiClientError({ kind: 'api', code: 'image.product_not_found', message: 'm', status: 404 }));
  });
  const getEnhancements = vi.fn(() => Promise.resolve({ items: [compositionVersion()], maxVersions: 100 }));
  const value: ViewerServices = {
    api: {
      getProduct,
      getProductCoverage: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.coverage_unavailable', message: 'm', status: 404 })),
      getProductMetadata: () =>
        Promise.resolve({ fields: [], calibration: null, fieldsTruncated: false } as unknown as Awaited<
          ReturnType<NonNullable<ViewerServices['api']['getProductMetadata']>>
        >),
      getProductPixel: vi.fn(),
      getProductNeighbors: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.not_in_listing', message: 'm', status: 404 })),
      getTilesManifest: () => Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
      getEnhancements,
    },
    fetcher: () => Promise.resolve(new Response(new Uint8Array([1, 2, 3]), { headers: { 'Content-Type': 'image/png' } })),
    retryDelayMs: 0,
  };
  return { value, getProduct, getEnhancements };
}

async function openViewer(found: ProductDetail, language?: 'pt-BR') {
  const s = services(found);
  const router = createMemoryRouter(
    [
      { path: '/image-viewer', element: <ImageViewerPage services={s.value} /> },
      { path: '/image-enhancement', element: <p>the enhancement</p> },
    ],
    { initialEntries: [`/image-viewer?product=${COMPOSITION_ID}&page=2&size=24`] },
  );
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return { router, ...s, ...view };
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

describe('the viewer of an RGB composition', () => {
  it('says it is a composition and links every parent, each with its role and channel', async () => {
    const { getProduct } = await openViewer(composed());
    const notice = screen.getByText('RGB composition', { selector: '.alert-title' }).closest('.alert');
    if (!(notice instanceof HTMLElement)) throw new Error('notice');
    const parents = within(notice).getByRole('list', { name: 'Sources of the composition' });
    expect(within(parents).getAllByRole('listitem').map((entry) => entry.textContent)).toEqual([
      'Red: Channel 7, Nov 14, 2026, 12:00:00 UTC Open the Red source in the viewer',
      'Green: Channel 13, Nov 14, 2026, 12:00:00 UTC Open the Green source in the viewer',
      'Blue: Channel 15, Nov 14, 2026, 12:00:00 UTC Open the Blue source in the viewer',
    ]);
    for (const [role, id] of [
      ['Red', RED],
      ['Green', GREEN],
      ['Blue', BLUE],
    ] as const) {
      const link = within(parents).getByRole('link', { name: `Open the ${role} source in the viewer` });
      expect(link).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${id}`);
      // The visible text is the accessible name (WCAG 2.5.3): a label that differs from it fails the browser audit.
      expect(link).toHaveTextContent(`Open the ${role} source in the viewer`);
      expect(link).not.toHaveAttribute('aria-label');
    }
    expect(getProduct).toHaveBeenCalledWith(RED, expect.anything());
    expect(getProduct).toHaveBeenCalledWith(GREEN, expect.anything());
    expect(getProduct).toHaveBeenCalledWith(BLUE, expect.anything());
    expect(within(notice).getByText(/The originals were not changed/)).toBeInTheDocument();
    // It is not announced as the enhancement of one image.
    expect(screen.queryByText('Open the original in the viewer')).not.toBeInTheDocument();
    expect(screen.queryByText(/Enhanced version of/)).not.toBeInTheDocument();
  });

  it('is a colour version: its pixel is read as a colour and it cannot be enhanced further', async () => {
    const { getEnhancements } = await openViewer(composed());
    // The versions of the red source, the primary parent, say how many channels it has.
    expect(getEnhancements).toHaveBeenCalledWith(RED, expect.anything());
    expect(screen.getByText(/This is a colour version: a picture to look at, not a calibrated measurement/)).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Enhance' })).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Enhance' })).toBeDisabled();
  });

  it('opens a parent from its link, keeping the gallery parameters', async () => {
    const user = userEvent.setup();
    const { router } = await openViewer(composed());
    await user.click(screen.getByRole('link', { name: 'Open the Green source in the viewer' }));
    await settle();
    expect(router.state.location.search).toContain(`product=${GREEN}`);
    expect(router.state.location.search).toContain('page=2');
  });

  it('is in Brazilian Portuguese', async () => {
    await openViewer(composed(), 'pt-BR');
    expect(screen.getByText('Composição RGB', { selector: '.alert-title' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Abrir a fonte Vermelho no visualizador' })).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Fontes da composição' })).toHaveTextContent('Vermelho: Canal 7');
    expect(screen.getByRole('button', { name: 'Aprimorar' })).toBeDisabled();
  });

  it('has no accessibility violation', async () => {
    const { container } = await openViewer(composed());
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('keeps the notice of an enhanced version for one that has a single parent', async () => {
    await openViewer(composed({ derivedFromAll: undefined }));
    expect(screen.getByText('Enhanced version', { selector: '.alert-title' })).toBeInTheDocument();
    expect(screen.queryByText('RGB composition', { selector: '.alert-title' })).not.toBeInTheDocument();
  });
});

describe('the notice of a composition on its own', () => {
  it('shows each parent as a link even while its details are not known yet or could not be read', async () => {
    const getProduct = vi.fn<ViewerServices['api']['getProduct']>((id) =>
      id === GREEN
        ? Promise.reject(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'm', status: null }))
        : Promise.resolve(item(id, channelOf[id] ?? null)),
    );
    render(
      <MemoryRouter>
        <TestProviders>
          <DerivedNotice product={composed()} original={RED} getProduct={getProduct} context={new URLSearchParams()} colour parents={PARENTS} />
        </TestProviders>
      </MemoryRouter>,
    );
    expect(screen.getByRole('link', { name: 'Open the Green source in the viewer' })).toHaveAttribute('href', `/image-viewer?product=${GREEN}`);
    await settle();
    expect(screen.getByRole('list', { name: 'Sources of the composition' })).toHaveTextContent('Red: Channel 7, Nov 14, 2026, 12:00:00 UTC');
    // The parent whose record could not be read keeps its role and its link.
    expect(screen.getByText('Green', { selector: 'strong' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the Green source in the viewer' })).toBeInTheDocument();
  });
});
