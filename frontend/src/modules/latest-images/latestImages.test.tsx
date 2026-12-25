// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isLatestProducts } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import {
  type CatalogChannel,
  type CatalogSatellite,
  type LatestProduct,
  PRODUCTS_CHANNEL,
  type ProductCatalog,
  type ProductDetail,
  type ProductsChanged,
  type SatelliteList,
} from '../../api/types';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import styles from '../../styles/components/latest-images.css?raw';
import { ageMinutes, relativeParts } from './age';
import { isStale, PREVIEW_RETRY_DELAY_MS } from './LatestImageCard';
import { LatestImagesPage } from './LatestImagesPage';
import { AGE_REFRESH_MS, cardKey, MAX_LATEST_CARDS, type LatestImagesServices, withProduct } from './useLatestImages';

// Synthetic data of the shape of GET /api/v1/products/latest and /catalog (the backend contract
// tests are crates/swr-api/tests/products.rs); the wording is invented for the tests.
const NOW = Date.parse('2026-11-16T13:00:00.000Z');
/** The link of a card to the viewer (each card has a second link, to the animation). */
const IN_THE_VIEWER = /in the viewer/;

function id(n: number): string {
  return n.toString(16).padStart(32, '0');
}

function latest(n: number, changes: Partial<LatestProduct> = {}): LatestProduct {
  return {
    id: id(n),
    satellite: 'sat-1',
    productType: 'image-abi',
    channel: '13',
    region: 'Full Disk',
    time: '2026-11-16T12:48:00.000Z',
    status: 'complete',
    width: 400,
    height: 200,
    ...changes,
  };
}

function channel(number: number): CatalogChannel {
  return {
    described: true,
    id: String(number),
    instrument: 'abi',
    number,
    wavelengthMicrometers: number + 0.35,
    category: 'infrared',
    shortName: { en: `Name ${String(number)}`, 'pt-BR': `Nome ${String(number)}` },
    shows: { en: 'Shows', 'pt-BR': 'Mostra' },
    uses: { en: 'Uses', 'pt-BR': 'Usos' },
    transmissions: ['hrit'],
    source: 's',
    verifiedOn: '2026-11-16',
    count: 1,
    latest: null,
    carriedByActiveTransmission: true,
  };
}

function catalogOf(repeat: number | null): ProductCatalog {
  const satellite: CatalogSatellite = {
    id: 'sat-1',
    name: 'Satellite 1',
    activeTransmission: 'hrit',
    productKinds: [
      {
        described: true,
        id: 'image-other',
        name: { en: 'Other imagery', 'pt-BR': 'Outras imagens' },
        description: { en: 'd', 'pt-BR': 'd' },
        virtualChannels: [],
        nominalRepeatMinutes: null,
        source: 's',
        verifiedOn: '2026-11-16',
        count: 1,
        latest: null,
      },
      {
        described: true,
        id: 'image-abi',
        name: { en: 'Imagery', 'pt-BR': 'Imagens' },
        description: { en: 'd', 'pt-BR': 'd' },
        virtualChannels: [],
        nominalRepeatMinutes: repeat,
        source: 's',
        verifiedOn: '2026-11-16',
        count: 2,
        latest: null,
      },
    ],
    channels: [channel(2), channel(13)],
  };
  return { satellites: [satellite] };
}

function satellitesOf(...ids: string[]): SatelliteList {
  return {
    revision: 'r',
    profiles: ids.map((value) => ({
      profile: { id: value, name: `Name of ${value}` },
      effectiveTransmissions: [],
      suggested: false,
      selectedBy: [],
    })),
    skipped: [],
    ignoredOverrides: [],
    selections: [],
    suggestion: null,
  } as unknown as SatelliteList;
}

function detailOf(product: LatestProduct, media: 'image' | 'other' = 'image'): ProductDetail {
  return {
    ...product,
    format: 'png',
    media,
    timeFromReception: false,
    widthPx: product.width,
    heightPx: product.height,
    bitDepth: null,
    reception: null,
    sizeBytes: 1,
    indexedAt: product.time,
    checksum: 'x',
    checksumAlgorithm: 'sha-256',
    plugin: 'p',
  };
}

interface Harness {
  readonly services: LatestImagesServices;
  readonly socket: SocketClient;
  readonly getLatestProducts: ReturnType<typeof vi.fn>;
  readonly getProduct: ReturnType<typeof vi.fn>;
  readonly notify: (data: ProductsChanged) => void;
  readonly unsubscribed: () => boolean;
}

function harness(first: LatestProduct[] | Error, options: { repeat?: number | null; satellites?: string[] } = {}): Harness {
  const getLatestProducts = vi.fn((satellite: string) =>
    first instanceof Error
      ? Promise.reject(first)
      : Promise.resolve({ satellite, items: first }),
  );
  const getProduct = vi.fn<(id: string) => Promise<ProductDetail>>();
  let listener: ((data: ProductsChanged) => void) | null = null;
  let active = false;
  const socket: SocketClient = {
    ...fakeSocketClient(),
    subscribe: ((channelName: string, _accept: unknown, subscriber: { onEvent: (event: { data: ProductsChanged }) => void }) => {
      expect(channelName).toBe(PRODUCTS_CHANNEL);
      active = true;
      listener = (data) => {
        subscriber.onEvent({ data });
      };
      return () => {
        active = false;
      };
    }) as SocketClient['subscribe'],
  };
  const catalog = catalogOf(options.repeat === undefined ? 30 : options.repeat);
  return {
    services: {
      api: {
        getLatestProducts,
        getProduct,
        getSatellites: vi.fn(() => Promise.resolve(satellitesOf(...(options.satellites ?? ['sat-1'])))),
        getCatalog: vi.fn(() => Promise.resolve(catalog)),
      },
      socket,
    },
    socket,
    getLatestProducts,
    getProduct,
    notify: (data) => {
      listener?.(data);
    },
    unsubscribed: () => !active,
  };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 6; i += 1) await Promise.resolve();
  });

async function open(h: Harness, language?: 'pt-BR') {
  const router = createMemoryRouter(
    [
      { path: '/latest-images', element: <LatestImagesPage services={h.services} /> },
      { path: '/image-viewer', element: <p>the viewer</p> },
    ],
    { initialEntries: ['/latest-images'] },
  );
  const view = render(
    <TestProviders language={language} socketClient={h.socket}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  return { router, ...view };
}

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval'] });
  vi.setSystemTime(NOW);
});
afterEach(() => {
  vi.useRealTimers();
});

describe('the rules of a card', () => {
  it('computes ages, staleness at twice the repeat time and the unit of the relative age', () => {
    expect(ageMinutes('2026-11-16T12:48:00.000Z', NOW)).toBe(12);
    expect(ageMinutes('2026-11-16T14:00:00.000Z', NOW)).toBe(0);
    expect(isStale(60, 30)).toBe(false);
    expect(isStale(61, 30)).toBe(true);
    expect(isStale(100_000, null)).toBe(false);
    expect(relativeParts(59)).toEqual({ value: 59, unit: 'minute' });
    expect(relativeParts(150)).toEqual({ value: 2, unit: 'hour' });
    expect(relativeParts(3 * 24 * 60)).toEqual({ value: 3, unit: 'day' });
  });

  it('replaces the card of the same kind, channel and region only by a newer image, and stays bounded', () => {
    const base = [latest(1), latest(2, { channel: '2' })];
    const newer = latest(3, { time: '2026-11-16T12:55:00.000Z' });
    expect(withProduct(base, newer).map((p) => p.id)).toEqual([id(3), id(2)]);
    expect(withProduct(base, latest(4, { time: '2026-11-16T10:00:00.000Z' }))).toBe(base);
    expect(withProduct(base, latest(1, { status: 'incomplete' }))[0]?.status).toBe('incomplete');
    expect(withProduct(base, latest(5, { region: 'Mesoscale 1' }))).toHaveLength(3);
    const full = Array.from({ length: MAX_LATEST_CARDS }, (_, n) => latest(n, { region: `R${String(n)}` }));
    expect(withProduct(full, latest(999, { region: 'new' }))).toBe(full);
    expect(cardKey(latest(1))).not.toBe(cardKey(latest(1, { channel: null })));
    // The products without a channel are told apart by their title (task 270); no title is one line, as before.
    expect(cardKey(latest(1, { channel: null, title: 'ACHA' }))).not.toBe(cardKey(latest(1, { channel: null, title: 'LST' })));
    expect(cardKey(latest(1, { channel: null }))).toBe(cardKey(latest(2, { channel: null })));
  });

  it('accepts the documented body and refuses a wrong one', () => {
    expect(isLatestProducts({ satellite: 's', items: [latest(1)] })).toBe(true);
    expect(isLatestProducts({ satellite: 's', items: [{ ...latest(1), status: 'bad' }] })).toBe(false);
    expect(isLatestProducts({ satellite: 's', items: [{ ...latest(1), title: 'ACHA' }] })).toBe(true);
    expect(isLatestProducts({ satellite: 's', items: [{ ...latest(1), title: 5 }] })).toBe(false);
    expect(isLatestProducts({ items: [] })).toBe(false);
  });
});

describe('the Latest Images page', () => {
  it('shows the loading state, then the cards', async () => {
    const h = harness([latest(1)]);
    const router = createMemoryRouter([{ path: '/latest-images', element: <LatestImagesPage services={h.services} /> }], {
      initialEntries: ['/latest-images'],
    });
    render(
      <TestProviders socketClient={h.socket}>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    expect(screen.getAllByRole('status').length).toBeGreaterThan(0);
    await settle();
    expect(screen.getByRole('link', { name: IN_THE_VIEWER })).toBeInTheDocument();
  });

  it('shows an error with a retry that loads again', async () => {
    const h = harness(new ApiClientError({ kind: 'network', message: 'down' } as never));
    await open(h);
    expect(screen.getAllByRole('alert').length).toBeGreaterThan(0);
    h.getLatestProducts.mockResolvedValue({ satellite: 'sat-1', items: [latest(1)] });
    act(() => {
      screen.getByRole('button', { name: /try again|retry/i }).click();
    });
    await settle();
    expect(screen.getByRole('link', { name: IN_THE_VIEWER })).toBeInTheDocument();
  });

  it('gives every card an Animate link to today of its product, and none to a product with no satellite', async () => {
    const h = harness([
      latest(1, { channel: '13', region: 'Full Disk' }),
      latest(2, { productType: 'image-other', channel: null, region: null }),
      latest(3, { productType: 'mystery', satellite: null }),
    ]);
    await open(h);
    const animate = screen.getAllByRole('link', { name: /^Animate /i });
    expect(animate).toHaveLength(2);
    const hrefs = animate.map((link) => link.getAttribute('href'));
    expect(hrefs).toContain(
      '/image-animation?satellite=sat-1&productType=image-abi&channel=13&region=Full+Disk&range=today-utc',
    );
    expect(hrefs).toContain('/image-animation?satellite=sat-1&productType=image-other&range=today-utc');
  });

  it('says so when no image of the satellite exists, and when there is no satellite', async () => {
    await open(harness([]));
    expect(screen.getByText('No images yet')).toBeInTheDocument();
    document.body.innerHTML = '';
    await open(harness([], { satellites: [] }));
    expect(screen.getByText('No satellites')).toBeInTheDocument();
  });

  it('orders the sections by the catalog and the cards by channel, with channel names and one link per card', async () => {
    const h = harness([
      latest(1, { productType: 'image-abi', channel: '13' }),
      latest(2, { productType: 'image-abi', channel: '2' }),
      latest(3, { productType: 'image-other', channel: null, region: null }),
      latest(4, { productType: 'mystery' }),
    ]);
    await open(h);
    const headings = screen.getAllByRole('heading', { level: 2 }).map((n) => n.textContent);
    expect(headings).toEqual(['Other imagery', 'Imagery', 'Product type mystery']);
    const imagery = screen.getByRole('region', { name: 'Imagery' });
    const links = within(imagery).getAllByRole('link', { name: IN_THE_VIEWER });
    expect(links.map((l) => l.textContent)).toEqual([
      expect.stringContaining('Channel 2 Name 2'),
      expect.stringContaining('Channel 13 Name 13'),
    ]);
    expect(links[0]).toHaveAttribute('href', `/image-viewer?product=${id(2)}`);
    const image = links[0]?.querySelector('img') as HTMLImageElement;
    expect(image).toHaveAttribute('src', `/api/v1/products/${id(2)}/preview?size=card`);
    expect(image).toHaveAttribute('loading', 'lazy');
    expect(image).toHaveAttribute('width', '400');
    expect(image).toHaveAttribute('height', '200');
    expect(within(imagery).getAllByText(/UTC/)[0]).toBeInTheDocument();
    expect(within(imagery).getAllByText('12 minutes ago')).toHaveLength(2);
  });

  it.each([undefined, 'pt-BR' as const])(
    'names a product with neither a rule nor a channel by its title, else by its product type, never "unknown" (task 270, %s)',
    async (language) => {
      const h = harness([
        latest(1, { channel: null, title: 'ACHA' }),
        latest(2, { channel: null, title: 'LST' }),
        latest(3, { productType: 'image-other', channel: null, region: null }),
        // The rule and the channel name a product before its title does.
        latest(4, { channel: null, rule: 'fc', title: 'Ignored' }),
        latest(5, { channel: '13', title: 'Ignored too' }),
      ]);
      await open(h, language);
      const text = document.body.textContent;
      expect(screen.getByText('ACHA')).toBeInTheDocument();
      expect(screen.getByText('LST')).toBeInTheDocument();
      // A product nothing names is shown under the label of its product type.
      expect(screen.getByText('image-other')).toBeInTheDocument();
      expect(text).not.toContain('Ignored');
      expect(text).toMatch(language === 'pt-BR' ? /Canal 13/ : /Channel 13/);
      expect(text).not.toMatch(/unknown|desconhecid/i);
    },
  );

  it('marks a product stale only beyond twice the repeat time, and never when the repeat is unknown', async () => {
    const old = latest(1, { time: '2026-11-16T11:59:00.000Z' }); // 61 minutes
    await open(harness([old, latest(2, { channel: '2', time: '2026-11-16T12:00:00.000Z' })], { repeat: 30 }));
    expect(screen.getAllByText('Stale')).toHaveLength(1);
    document.body.innerHTML = '';
    await open(harness([old], { repeat: null }));
    expect(screen.queryByText('Stale')).toBeNull();
  });

  it('refreshes the ages every 30 s and pauses the timer while the tab is hidden', async () => {
    const h = harness([latest(1)]);
    await open(h);
    expect(screen.getByText('12 minutes ago')).toBeInTheDocument();
    act(() => {
      vi.advanceTimersByTime(AGE_REFRESH_MS * 2);
    });
    expect(screen.getByText('13 minutes ago')).toBeInTheDocument();
    Object.defineProperty(document, 'hidden', { configurable: true, value: true });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
      vi.advanceTimersByTime(10 * 60_000);
    });
    expect(screen.getByText('13 minutes ago')).toBeInTheDocument();
    Object.defineProperty(document, 'hidden', { configurable: true, value: false });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
    expect(screen.getByText('23 minutes ago')).toBeInTheDocument();
  });

  it('replaces a card live when a newer image arrives and never polls', async () => {
    const h = harness([latest(1)]);
    await open(h);
    h.getProduct.mockResolvedValue(detailOf(latest(2, { time: '2026-11-16T12:58:00.000Z' })));
    act(() => {
      h.notify({ event: 'indexed', id: id(2) });
    });
    await settle();
    expect(screen.getAllByRole('link', { name: IN_THE_VIEWER })).toHaveLength(1);
    expect(screen.getByRole('link', { name: IN_THE_VIEWER })).toHaveAttribute('href', `/image-viewer?product=${id(2)}`);
    expect(screen.getByText('2 minutes ago')).toBeInTheDocument();
    // An image of another satellite, a text product and an older image change nothing.
    h.getProduct.mockResolvedValueOnce(detailOf(latest(3, { satellite: 'other-1', time: '2026-11-16T12:59:00.000Z' })));
    h.getProduct.mockResolvedValueOnce(detailOf(latest(4, { time: '2026-11-16T12:59:00.000Z' }), 'other'));
    h.getProduct.mockResolvedValueOnce(detailOf(latest(5, { time: '2026-11-16T10:00:00.000Z' })));
    for (const n of [3, 4, 5]) {
      act(() => {
        h.notify({ event: 'indexed', id: id(n) });
      });
      await settle();
    }
    expect(screen.getByRole('link', { name: IN_THE_VIEWER })).toHaveAttribute('href', `/image-viewer?product=${id(2)}`);
    act(() => {
      vi.advanceTimersByTime(10 * 60_000);
    });
    expect(h.getLatestProducts).toHaveBeenCalledTimes(1);
    // A removal loads the list again.
    act(() => {
      h.notify({ event: 'removed', id: id(2) });
    });
    await settle();
    expect(h.getLatestProducts).toHaveBeenCalledTimes(2);
  });

  it('unsubscribes when the page is left', async () => {
    const h = harness([latest(1)]);
    const { unmount } = await open(h);
    expect(h.unsubscribed()).toBe(false);
    unmount();
    expect(h.unsubscribed()).toBe(true);
  });

  it('shows the neutral placeholder for a preview that is not ready and asks once more after 10 s', async () => {
    await open(harness([latest(1)]));
    const first = document.querySelector('img.latest-image') as HTMLImageElement;
    act(() => {
      first.dispatchEvent(new Event('error'));
    });
    expect(document.querySelector('img.latest-image')).toBeNull();
    expect(document.querySelector('.thumb-placeholder')).not.toBeNull();
    act(() => {
      vi.advanceTimersByTime(PREVIEW_RETRY_DELAY_MS);
    });
    const second = document.querySelector('img.latest-image') as HTMLImageElement;
    expect(second).toHaveAttribute('src', `/api/v1/products/${id(1)}/preview?size=card&retry=1`);
    act(() => {
      second.dispatchEvent(new Event('error'));
      vi.advanceTimersByTime(PREVIEW_RETRY_DELAY_MS * 3);
    });
    expect(document.querySelector('img.latest-image')).toBeNull();
    expect(document.querySelector('.thumb-placeholder')).not.toBeNull();
  });

  it('has the same texts in Brazilian Portuguese', async () => {
    await open(harness([latest(1, { time: '2026-11-16T10:00:00.000Z' })]), 'pt-BR');
    expect(screen.getByText('Imagens')).toBeInTheDocument();
    expect(screen.getByText('Atrasada')).toBeInTheDocument();
    expect(screen.getByText('há 3 horas')).toBeInTheDocument();
  });

  it('has no accessibility violation in either theme', async () => {
    vi.useRealTimers();
    const h = harness([latest(1), latest(2, { channel: '2', time: '2026-11-16T09:00:00.000Z' })]);
    const router = createMemoryRouter([{ path: '/', element: <LatestImagesPage services={h.services} /> }]);
    await expectAccessibleInBothThemes(
      <TestProviders socketClient={h.socket}>
        <RouterProvider router={router} />
      </TestProviders>,
    );
  });

  it('keeps two columns and no horizontal overflow at 360 px, with the proportion of the image from the row', () => {
    expect(styles).toContain('repeat(auto-fill, minmax(14rem, 1fr))');
    expect(styles).toMatch(/@media \(max-width: 560px\)[^}]*repeat\(2, minmax\(0, 1fr\)\)/);
    expect(styles).toContain('min-width: 0');
    expect(styles).not.toMatch(/(?<![-\w])width:\s*\d{3,}px/);
  });
});
