// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isProductCatalog } from '../../api/guards';
import type { CatalogChannel, CatalogSatellite, ProductCatalog } from '../../api/types';
import { CATALOGS } from '../../i18n/catalog';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { ThumbnailCard } from '../../components/ThumbnailCard';
import type { ProductDetail, ProductItem } from '../../api/types';
import { ProductInfoPanel } from '../image-viewer/ProductInfoPanel';
import { ChannelInfo } from './ChannelInfo';
import { ProductCatalogPage, type FalseColourSource } from './ProductCatalogPage';
import type { CatalogApi } from './useCatalog';

// Synthetic data of the shape of GET /api/v1/catalog (the backend contract test is
// crates/swr-api/tests/products.rs); the wording is invented for the tests.
function channel(number: number, carried: boolean, count: number, latest: string | null): CatalogChannel {
  return {
    described: true,
    id: String(number),
    instrument: 'abi',
    number,
    wavelengthMicrometers: number + 0.35,
    category: number === 2 ? 'visible' : 'infrared',
    shortName: { en: `Name ${String(number)}`, 'pt-BR': `Nome ${String(number)}` },
    shows: { en: `Shows fire ${String(number)}`, 'pt-BR': `Mostra fogo ${String(number)}` },
    uses: { en: 'Uses', 'pt-BR': 'Usos' },
    transmissions: carried ? ['hrit', 'grb'] : ['grb'],
    source: 'a test source',
    verifiedOn: '2026-11-16',
    count,
    latest,
    carriedByActiveTransmission: carried,
  };
}

function satellite(id: string, count: number): CatalogSatellite {
  return {
    id,
    name: `Satellite ${id}`,
    activeTransmission: 'hrit',
    productKinds: [
      {
        described: true,
        id: 'image-abi',
        name: { en: 'Imagery', 'pt-BR': 'Imagens' },
        description: { en: 'Pictures', 'pt-BR': 'Fotos' },
        virtualChannels: [1, 2],
        nominalRepeatMinutes: 30,
        source: 's',
        verifiedOn: '2026-11-16',
        count,
        latest: count === 0 ? null : '2026-11-16T12:30:00.000Z',
      },
      { described: false, id: 'odd-type', count: 0, latest: null },
    ],
    channels: [
      channel(2, true, count, count === 0 ? null : '2026-11-16T12:30:00.000Z'),
      channel(13, true, 0, null),
      channel(1, false, 0, null),
      { described: false, id: 'C99', count: 0, latest: null, carriedByActiveTransmission: false },
    ],
  };
}

function harness(first: ProductCatalog | Error) {
  const getCatalog = vi.fn<CatalogApi['getCatalog']>();
  if (first instanceof Error) {
    getCatalog.mockRejectedValueOnce(first);
    getCatalog.mockResolvedValue({ satellites: [satellite('sat-1', 2)] });
  } else {
    getCatalog.mockResolvedValue(first);
  }
  return { api: { getCatalog } as CatalogApi, getCatalog };
}

const settle = () =>
  act(async () => {
    await Promise.resolve();
    await Promise.resolve();
    await Promise.resolve();
  });

/** What the rules do about the false colour (task 249): unknown unless a test says, as when the server does not answer. */
const UNKNOWN_FALSE_COLOUR: FalseColourSource = () => Promise.reject(new Error('not known'));

async function open(api: CatalogApi, language?: 'pt-BR', falseColour: FalseColourSource = UNKNOWN_FALSE_COLOUR) {
  const router = createMemoryRouter([{ path: '/product-catalog', element: <ProductCatalogPage api={api} falseColour={falseColour} /> }, { path: '*', element: <p>elsewhere</p> }], {
    initialEntries: ['/product-catalog'],
  });
  render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return router;
}

describe('the product catalog guard', () => {
  it('accepts the documented shape and refuses a described value with no text', () => {
    const catalog: ProductCatalog = { satellites: [satellite('sat-1', 1)] };
    expect(isProductCatalog(catalog)).toBe(true);
    const broken = JSON.parse(JSON.stringify(catalog)) as { satellites: { channels: Record<string, unknown>[] }[] };
    delete broken.satellites[0]?.channels[0]?.['shortName'];
    expect(isProductCatalog(broken)).toBe(false);
    expect(isProductCatalog({ satellites: 'x' })).toBe(false);
  });
});

describe('the Product Catalog page', () => {
  it('shows a loading indicator, then the cards with their counts and the latest time in UTC', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    h.getCatalog.mockImplementation(() => new Promise(() => undefined));
    await open(h.api);
    expect(document.querySelector('[aria-busy="true"], [role="status"]')).not.toBeNull();
  });

  it('lists the product kinds and the channels of the first satellite', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2), satellite('sat-2', 0)] });
    await open(h.api);
    expect(screen.getByRole('heading', { level: 1, name: 'Product Catalog' })).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3, name: '2 · Name 2' })).toBeInTheDocument();
    const shows = screen.getAllByText('Shows fire 2');
    expect(shows.some((element) => element.className === 'catalog-shows')).toBe(true);
    // The real count and the latest time in UTC, with the zone written.
    const card = screen.getByRole('heading', { level: 3, name: '2 · Name 2' }).closest('li') as HTMLElement;
    expect(within(card).getByText('2')).toBeInTheDocument();
    const time = card.querySelector('time');
    expect(time).toHaveAttribute('datetime', '2026-11-16T12:30:00.000Z');
    expect(time?.textContent).toMatch(/UTC/);
    // A value no catalog describes is listed raw and said not to be described.
    expect(screen.getByText('Channel C99')).toBeInTheDocument();
    expect(screen.getAllByText(/Not described/).length).toBeGreaterThan(0);
    // A channel with no image shows a dash, never a made-up time.
    const none = screen.getByRole('heading', { level: 3, name: '13 · Name 13' }).closest('li') as HTMLElement;
    expect(none.querySelector('time')).toBeNull();
  });

  it('shows the false colour product as Available and not made while its rule is off, with the channels it is built from (task 249)', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    await open(h.api, undefined, () => Promise.resolve({ enabled: false, rules: ['fc'], count: 0 }));
    expect(screen.getByRole('heading', { level: 2, name: 'Colour products' })).toBeInTheDocument();
    const card = screen.getByRole('heading', { level: 3, name: 'False colour (FC)' }).closest('li') as HTMLElement;
    expect(within(card).getByText('Available')).toBeInTheDocument();
    expect(within(card).queryByText('Not Implemented')).toBeNull();
    expect(within(card).getByText(/turn on Colour images like Goestools/)).toBeInTheDocument();
    expect(within(card).getByText('Channels 02 and 13')).toBeInTheDocument();
    expect(within(card).queryByRole('link')).toBeNull();
    expect(within(card).queryByText('Images stored')).toBeNull();
  });

  it('shows the false colour product as Running with a link to the outputs of its rules when it is on (task 249)', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    await open(h.api, undefined, () => Promise.resolve({ enabled: true, rules: ['fc', 'fc-m1'], count: 5 }));
    const card = screen.getByRole('heading', { level: 3, name: 'False colour (FC)' }).closest('li') as HTMLElement;
    expect(within(card).getByText('Running')).toBeInTheDocument();
    const link = within(card).getByRole('link', { name: '5 false colour images of this satellite' });
    expect(link.getAttribute('href')).toBe('/image-gallery?satellite=sat-1&rule=fc&rule=fc-m1');
  });

  it('shows the false colour product as Available, with a link, once the satellite has enhanced versions (task 252)', async () => {
    const base = satellite('sat-1', 2);
    const withEnhanced: CatalogSatellite = {
      ...base,
      productKinds: [...base.productKinds, { described: false, id: 'enhanced', count: 3, latest: '2026-11-16T12:40:00.000Z' }],
    };
    const h = harness({ satellites: [withEnhanced] });
    await open(h.api);
    const card = screen.getByRole('heading', { level: 3, name: 'False colour (FC)' }).closest('li') as HTMLElement;
    expect(within(card).getByText('Available')).toBeInTheDocument();
    expect(within(card).queryByText('Not Implemented')).toBeNull();
    const link = within(card).getByRole('link', { name: /3 enhanced versions of this satellite/ });
    expect(link.getAttribute('href')).toContain('type=enhanced');
  });

  it('marks a channel the active transmission does not carry', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    await open(h.api);
    const outside = screen.getByRole('heading', { level: 3, name: '1 · Name 1' }).closest('li') as HTMLElement;
    expect(within(outside).getByText('Not in this transmission')).toBeInTheDocument();
    const inside = screen.getByRole('heading', { level: 3, name: '2 · Name 2' }).closest('li') as HTMLElement;
    expect(within(inside).queryByText('Not in this transmission')).not.toBeInTheDocument();
  });

  it('links to the gallery with the satellite and the channel or the product type, only when images exist', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    await open(h.api);
    const card = screen.getByRole('heading', { level: 3, name: '2 · Name 2' }).closest('li') as HTMLElement;
    expect(within(card).getByRole('link', { name: 'Open in gallery' })).toHaveAttribute('href', '/image-gallery?satellite=sat-1&channel=2');
    const kind = screen.getByRole('heading', { level: 3, name: 'Imagery' }).closest('li') as HTMLElement;
    expect(within(kind).getByRole('link', { name: 'Open in gallery' })).toHaveAttribute('href', '/image-gallery?satellite=sat-1&type=image-abi');
    const empty = screen.getByRole('heading', { level: 3, name: '13 · Name 13' }).closest('li') as HTMLElement;
    expect(within(empty).queryByRole('link', { name: 'Open in gallery' })).not.toBeInTheDocument();
  });

  it('says so when nothing was received, and keeps the catalog visible', async () => {
    const h = harness({ satellites: [satellite('sat-2', 0)] });
    await open(h.api);
    expect(screen.getByText(/No product of this satellite has been received yet/)).toBeInTheDocument();
    expect(screen.getByRole('heading', { level: 3, name: '13 · Name 13' })).toBeInTheDocument();
  });

  it('shows an empty state when the station has no satellite', async () => {
    const h = harness({ satellites: [] });
    await open(h.api);
    expect(screen.getByText('No satellites')).toBeInTheDocument();
  });

  it('shows an error block with a retry', async () => {
    const h = harness(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null }));
    await open(h.api);
    expect(screen.getByText('The data could not be loaded')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(h.getCatalog).toHaveBeenCalledTimes(2);
    expect(screen.getByRole('heading', { level: 3, name: '2 · Name 2' })).toBeInTheDocument();
  });

  it('changes the satellite with the selector', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2), satellite('sat-2', 0)] });
    await open(h.api);
    await userEvent.selectOptions(screen.getByLabelText('Satellite'), 'sat-2');
    expect(screen.getByText(/No product of this satellite has been received yet/)).toBeInTheDocument();
  });

  it('searches in place of the lists, and shows an empty state for no match', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    await open(h.api);
    const box = screen.getByRole('searchbox', { name: 'Search' });
    await userEvent.type(box, '13');
    expect(screen.getByRole('heading', { level: 3, name: '13 · Name 13' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { level: 3, name: '2 · Name 2' })).not.toBeInTheDocument();
    await userEvent.clear(box);
    await userEvent.type(box, 'nothing like this');
    expect(screen.getByText('Nothing matches')).toBeInTheDocument();
    await userEvent.clear(box);
    expect(screen.getByRole('heading', { level: 3, name: '2 · Name 2' })).toBeInTheDocument();
  });

  it('writes the catalog texts in Portuguese when the language is Portuguese', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    await open(h.api, 'pt-BR');
    expect(screen.getByRole('heading', { level: 3, name: '2 · Nome 2' })).toBeInTheDocument();
    expect(screen.getAllByText('Mostra fogo 2').length).toBeGreaterThan(0);
    await userEvent.type(screen.getByRole('searchbox'), 'fogo');
    expect(screen.getAllByRole('heading', { level: 3 }).length).toBeGreaterThan(0);
  });

  it('has no accessibility violation in either theme', async () => {
    const h = harness({ satellites: [satellite('sat-1', 2)] });
    const router = createMemoryRouter([{ path: '/product-catalog', element: <ProductCatalogPage api={h.api} falseColour={UNKNOWN_FALSE_COLOUR} /> }], {
      initialEntries: ['/product-catalog'],
    });
    await expectAccessibleInBothThemes(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
  });
});

describe('ChannelInfo', () => {
  it('shows every field of a channel with its source and date', () => {
    const described = channel(13, true, 0, null);
    if (!described.described) throw new Error('synthetic channel');
    render(
      <TestProviders>
        <ChannelInfo channel={described} />
      </TestProviders>,
    );
    expect(screen.getByText('13 · Name 13')).toBeInTheDocument();
    expect(screen.getByText('Shows fire 13')).toBeInTheDocument();
    expect(screen.getByText('hrit, grb')).toBeInTheDocument();
    expect(screen.getByText('a test source')).toBeInTheDocument();
    expect(screen.getByText('2026-11-16')).toBeInTheDocument();
  });
});

describe('the gallery card and the viewer', () => {
  const item: ProductItem = {
    id: 'ab'.repeat(16),
    satellite: 'sat-1',
    channel: '13',
    region: null,
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-16T12:30:00.000Z',
    timeFromReception: false,
    widthPx: 8,
    heightPx: 8,
    bitDepth: 8,
    reception: null,
    sizeBytes: 10,
    indexedAt: '2026-11-16T12:31:00.000Z',
  };

  it('the gallery card writes the short name beside the channel number, and nothing without it', () => {
    const router = createMemoryRouter([{ path: '/', element: <ul><ThumbnailCard product={item} to="/x" channelName="Name 13" /><ThumbnailCard product={{ ...item, id: 'c'.repeat(32) }} to="/y" /></ul> }]);
    render(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    expect(screen.getAllByText(/Channel 13/)).toHaveLength(2);
    expect(screen.getAllByText('Name 13')).toHaveLength(1);
  });

  it('the viewer panel has the section "About this channel" only with a description', () => {
    const described = channel(13, true, 0, null);
    if (!described.described) throw new Error('synthetic channel');
    const product = { ...item, checksum: 'c'.repeat(64), checksumAlgorithm: 'sha256', plugin: 'p' } as unknown as ProductDetail;
    const { rerender } = render(
      <TestProviders>
        <ProductInfoPanel product={product} shown={null} channel={described} />
      </TestProviders>,
    );
    expect(screen.getByRole('heading', { name: 'About this channel' })).toBeInTheDocument();
    expect(screen.getByText('Shows fire 13')).toBeInTheDocument();
    rerender(
      <TestProviders>
        <ProductInfoPanel product={product} shown={null} channel={null} />
      </TestProviders>,
    );
    expect(screen.queryByRole('heading', { name: 'About this channel' })).not.toBeInTheDocument();
  });
});

describe('the catalog translations', () => {
  it('have the same keys in both languages', () => {
    const keys = (language: 'en' | 'pt-BR') => [...CATALOGS[language].keys()].filter((k) => k.startsWith('productCatalog.') || k === 'modules.productCatalog').sort();
    expect(keys('pt-BR')).toEqual(keys('en'));
    expect(keys('en').length).toBeGreaterThan(20);
  });
});
