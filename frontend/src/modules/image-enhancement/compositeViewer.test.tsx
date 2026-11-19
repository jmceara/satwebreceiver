// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, MemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { ParentRef, ProductDetail } from '../../api/types';
import { SOURCE_IDS } from '../../test/compositionFixtures';
import { COMPOSITE_ID, compositeVersion } from '../../test/compositeFixtures';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { DerivedNotice } from '../image-viewer/DerivedNotice';
import { ImageViewerPage, type ViewerServices } from '../image-viewer/ImageViewerPage';

const TWO = SOURCE_IDS['2'];
const THIRTEEN = SOURCE_IDS['13'];
const FIFTEEN = SOURCE_IDS['15'];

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

const PARENTS: readonly ParentRef[] = [
  { slot: 'base.red', id: TWO },
  { slot: 'base.green', id: THIRTEEN },
  { slot: 'top', id: FIFTEEN },
];

const composite = (changes: Partial<ProductDetail> = {}): ProductDetail =>
  item(COMPOSITE_ID, null, {
    productType: 'enhanced',
    derivedFrom: TWO,
    derivedFromAll: PARENTS,
    ...changes,
  });

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

const channelOf: Record<string, string> = {
  [TWO]: '2',
  [THIRTEEN]: '13',
  [FIFTEEN]: '15',
};

function services(found: ProductDetail) {
  const getProduct = vi.fn<ViewerServices['api']['getProduct']>((id) => {
    if (id === COMPOSITE_ID) return Promise.resolve(found);
    const channel = channelOf[id];
    if (channel !== undefined) return Promise.resolve(item(id, channel));
    return Promise.reject(
      new ApiClientError({
        kind: 'api',
        code: 'image.product_not_found',
        message: 'm',
        status: 404,
      }),
    );
  });
  const value: ViewerServices = {
    api: {
      getProduct,
      getProductCoverage: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.coverage_unavailable',
            message: 'm',
            status: 404,
          }),
        ),
      getProductMetadata: () =>
        Promise.resolve({
          fields: [],
          calibration: null,
          fieldsTruncated: false,
        } as unknown as Awaited<ReturnType<NonNullable<ViewerServices['api']['getProductMetadata']>>>),
      getProductPixel: vi.fn(),
      getProductNeighbors: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.not_in_listing',
            message: 'm',
            status: 404,
          }),
        ),
      getTilesManifest: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'image.rendition_unavailable',
            message: 'm',
            status: 422,
          }),
        ),
      getEnhancements: () => Promise.resolve({ items: [compositeVersion()], maxVersions: 100 }),
    },
    fetcher: () =>
      Promise.resolve(
        new Response(new Uint8Array([1, 2, 3]), {
          headers: { 'Content-Type': 'image/png' },
        }),
      ),
    retryDelayMs: 0,
  };
  return { value, getProduct };
}

async function openViewer(found: ProductDetail, language?: 'pt-BR') {
  const s = services(found);
  const router = createMemoryRouter(
    [
      {
        path: '/image-viewer',
        element: <ImageViewerPage services={s.value} />,
      },
      { path: '/image-enhancement', element: <p>the enhancement</p> },
    ],
    {
      initialEntries: [`/image-viewer?product=${COMPOSITE_ID}&page=2&size=24`],
    },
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
  Object.defineProperty(URL, 'createObjectURL', {
    value: () => `blob:test/${String((next += 1))}`,
    configurable: true,
  });
  Object.defineProperty(URL, 'revokeObjectURL', {
    value: () => undefined,
    configurable: true,
  });
});

afterEach(() => {
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('the viewer of a composite', () => {
  it('says it is a composite and links every parent, each with its slot and channel', async () => {
    const { getProduct } = await openViewer(composite());
    const notice = screen.getByText('Composite', { selector: '.alert-title' }).closest('.alert');
    if (!(notice instanceof HTMLElement)) throw new Error('notice');
    const parents = within(notice).getByRole('list', {
      name: 'Sources of the composition',
    });
    expect(
      within(parents)
        .getAllByRole('listitem')
        .map((entry) => entry.textContent),
    ).toEqual([
      'Base · Red: Channel 2, Nov 14, 2026, 12:00:00 UTC Open the Base · Red source in the viewer',
      'Base · Green: Channel 13, Nov 14, 2026, 12:00:00 UTC Open the Base · Green source in the viewer',
      'Top: Channel 15, Nov 14, 2026, 12:00:00 UTC Open the Top source in the viewer',
    ]);
    for (const [name, id] of [
      ['Base · Red', TWO],
      ['Base · Green', THIRTEEN],
      ['Top', FIFTEEN],
    ] as const) {
      const link = within(parents).getByRole('link', {
        name: `Open the ${name} source in the viewer`,
      });
      expect(link).toHaveAttribute('href', `/image-viewer?page=2&size=24&product=${id}`);
      // The visible text is the accessible name (WCAG 2.5.3).
      expect(link).toHaveTextContent(`Open the ${name} source in the viewer`);
      expect(link).not.toHaveAttribute('aria-label');
    }
    expect(getProduct).toHaveBeenCalledWith(TWO, expect.anything());
    expect(getProduct).toHaveBeenCalledWith(FIFTEEN, expect.anything());
    expect(within(notice).getByText(/The originals were not changed/)).toBeInTheDocument();
    // It is neither an enhancement of one image nor an RGB composition.
    expect(screen.queryByText('Open the original in the viewer')).not.toBeInTheDocument();
    expect(screen.queryByText(/Enhanced version of/)).not.toBeInTheDocument();
    expect(screen.queryByText('RGB composition', { selector: '.alert-title' })).not.toBeInTheDocument();
  });

  it('is a colour version, which cannot be enhanced further', async () => {
    await openViewer(composite());
    expect(screen.getByText(/This is a colour version: a picture to look at, not a calibrated measurement/)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Enhance' })).toBeDisabled();
  });

  it('is in Brazilian Portuguese', async () => {
    await openViewer(composite(), 'pt-BR');
    expect(screen.getByText('Composto', { selector: '.alert-title' })).toBeInTheDocument();
    expect(
      screen.getByRole('link', {
        name: 'Abrir a fonte Base · Vermelho no visualizador',
      }),
    ).toBeInTheDocument();
    expect(screen.getByRole('list', { name: 'Fontes da composição' })).toHaveTextContent('Topo: Canal 15');
  });

  it('keeps the notice of an RGB composition for parents named by role', async () => {
    await openViewer(
      composite({
        derivedFromAll: [
          { role: 'red', id: TWO },
          { role: 'green', id: THIRTEEN },
          { role: 'blue', id: FIFTEEN },
        ],
      }),
    );
    expect(screen.getByText('RGB composition', { selector: '.alert-title' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open the Red source in the viewer' })).toBeInTheDocument();
  });

  it('has no accessibility violation', async () => {
    const { container } = await openViewer(composite());
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('the notice of a composite on its own', () => {
  it('shows each parent as a link even while its details are not known yet or could not be read', async () => {
    const getProduct = vi.fn<ViewerServices['api']['getProduct']>((id) =>
      id === THIRTEEN
        ? Promise.reject(
            new ApiClientError({
              kind: 'network',
              code: 'client.network_error',
              message: 'm',
              status: null,
            }),
          )
        : Promise.resolve(item(id, channelOf[id] ?? null)),
    );
    render(
      <MemoryRouter>
        <TestProviders>
          <DerivedNotice product={composite()} original={TWO} getProduct={getProduct} context={new URLSearchParams()} colour parents={PARENTS} />
        </TestProviders>
      </MemoryRouter>,
    );
    expect(
      screen.getByRole('link', {
        name: 'Open the Base · Green source in the viewer',
      }),
    ).toHaveAttribute('href', `/image-viewer?product=${THIRTEEN}`);
    await settle();
    expect(screen.getByRole('list', { name: 'Sources of the composition' })).toHaveTextContent('Base · Red: Channel 2, Nov 14, 2026, 12:00:00 UTC');
    // The parent whose record could not be read keeps its slot and its link.
    expect(screen.getByText('Base · Green', { selector: 'strong' })).toBeInTheDocument();
    expect(
      screen.getByRole('link', {
        name: 'Open the Base · Green source in the viewer',
      }),
    ).toBeInTheDocument();
  });
});
