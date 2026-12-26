// SPDX-License-Identifier: GPL-3.0-or-later

import { act, cleanup, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../api/errors';
import {
  isPublicGallery,
  isPublicProductList,
  parseSelector,
  publicAnimationUrl,
  publicProductQuery,
  publicTileUrl,
  type PublicGallery,
  type PublicProduct,
} from '../api/publicGallery';
import { I18nProvider } from '../i18n/I18nProvider';
import css from '../styles/components/public-gallery.css?raw';
import { accessibilityViolations } from '../test/axe';
import { ago, autoPeriod, isFullDisk, lookOf, periodChoices, regionName, shortName } from './naming';
import { PublicGalleryApp, type PublicGalleryClient } from './PublicGalleryApp';

const NOW = Date.parse('2026-11-23T15:00:00Z');

const GALLERY: PublicGallery = {
  title: 'Sky over the station',
  maxAgeDays: 7,
  products: [
    { selector: 'rule:false-colour-fc', kind: 'rule', value: 'false-colour-fc', name: 'False colour (FC)' },
    { selector: 'channel:13', kind: 'channel', value: '13' },
  ],
  station: null,
};

function product(id: string, minutesAgo: number, overrides: Partial<PublicProduct> = {}): PublicProduct {
  return {
    id,
    product: 'rule:false-colour-fc',
    satellite: 'goes-19',
    channel: '13',
    region: 'Full Disk',
    rule: 'false-colour-fc',
    title: null,
    status: 'complete',
    time: new Date(NOW - minutesAgo * 60_000).toISOString(),
    widthPx: 5424,
    heightPx: 5424,
    ...overrides,
  };
}

const FC = product('a'.repeat(32), 10);
const IR = product('b'.repeat(32), 20, { product: 'channel:13', rule: null });

function client(overrides: Partial<PublicGalleryClient> = {}): PublicGalleryClient {
  return {
    getPublicGallery: vi.fn(() => Promise.resolve(GALLERY)),
    getPublicLatest: vi.fn(() => Promise.resolve({ items: [FC, IR] })),
    getPublicProducts: vi.fn(() => Promise.resolve({ items: [FC, IR], total: 2, nextCursor: null })),
    searchPublicGallery: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicTilesManifest: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicOverlay: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicPixel: vi.fn(() => Promise.reject(new Error('not used'))),
    getPublicValues: vi.fn(() => Promise.resolve({})),
    ...overrides,
  };
}

function renderPage(api: PublicGalleryClient) {
  // The viewer asks for images with this fetcher; the page never needs a session.
  const fetcher = vi.fn(() => Promise.resolve(new Response(new Blob(), { status: 503 })));
  return render(
    <I18nProvider initialLanguage="en">
      <PublicGalleryApp api={api} fetcher={fetcher} now={() => NOW} />
    </I18nProvider>,
  );
}

describe('the public gallery page', () => {
  it('renders without a session the latest image, the products and the grid, and links to nothing private but the sign-in screen', async () => {
    const api = client();
    const { container } = renderPage(api);
    expect(await screen.findByRole('heading', { level: 1, name: 'False colour (FC)' })).toBeInTheDocument();
    expect(screen.getByText('Sky over the station')).toBeInTheDocument();
    expect(screen.getByRole('heading', { name: 'Latest by product' })).toBeInTheDocument();
    await screen.findByText('2 images');
    expect(screen.getAllByRole('button', { name: /^Open Channel 13, / }).length).toBeGreaterThan(0);
    expect(screen.getByText('Today')).toBeInTheDocument();
    expect(screen.getByText("The station's location is not published.")).toBeInTheDocument();
    for (const link of container.querySelectorAll('a[href]')) {
      const href = link.getAttribute('href') ?? '';
      expect(href.startsWith('/api/v1/public/gallery/') || href === '#main-content' || href === '/?signin', href).toBe(true);
    }
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('shows every chip of a long selector list, wrapped and without a scroll area', async () => {
    const products = Array.from({ length: 25 }, (_, i) => ({
      selector: `channel:${String(i + 1)}`,
      kind: 'channel' as const,
      value: String(i + 1),
    }));
    const api = client({ getPublicGallery: vi.fn(() => Promise.resolve({ ...GALLERY, products })) });
    const { container } = renderPage(api);
    await screen.findByText('2 images');
    const group = container.querySelector('.pg-chips');
    expect(group).not.toBeNull();
    expect(within(group as HTMLElement).getAllByRole('button')).toHaveLength(26);
    expect(container.querySelector('.pg-filters-tall')).not.toBeNull();
    const rule = /\.pg-chips \{[^}]*\}/.exec(css)?.[0] ?? '';
    expect(rule).toContain('flex-wrap: wrap');
    expect(rule).not.toContain('overflow-x');
  });

  it('filters the grid by product and period through the public list only', async () => {
    const api = client();
    renderPage(api);
    await screen.findByText('2 images');
    fireEvent.click(screen.getByRole('button', { name: 'Channel 13', pressed: false }));
    await waitFor(() => {
      expect(api.getPublicProducts).toHaveBeenLastCalledWith(
        expect.objectContaining({ products: ['channel:13'] }),
        expect.anything(),
      );
    });
    fireEvent.click(screen.getByRole('button', { name: '7 days' }));
    await waitFor(() => {
      const query = vi.mocked(api.getPublicProducts).mock.lastCall?.[0];
      expect(Date.parse(query?.from ?? '')).toBe(NOW - 7 * 86_400_000);
    });
  });

  it('opens the viewer with zoom, details and download, and closes it with Escape', async () => {
    renderPage(client());
    await screen.findByRole('heading', { level: 1, name: 'False colour (FC)' });
    const [first] = screen.getAllByRole('button', { name: /^Open False colour \(FC\), / });
    if (first === undefined) throw new Error('no image to open');
    fireEvent.click(first);
    const dialog = await screen.findByRole('dialog', { name: 'False colour (FC)' });
    expect(within(dialog).getByRole('button', { name: 'Zoom in' })).toBeInTheDocument();
    expect(within(dialog).getByRole('link', { name: 'Download' })).toHaveAttribute(
      'href',
      `/api/v1/public/gallery/products/${FC.id}/download`,
    );
    fireEvent.click(within(dialog).getByRole('button', { name: 'Details' }));
    expect(within(dialog).getByText('5424 × 5424')).toBeInTheDocument();
    act(() => {
      fireEvent.keyDown(document, { key: 'Escape' });
    });
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('offers the map layers and the readout only for an image that has a navigation', async () => {
    const georeferenced = {
      id: FC.id,
      georeferenced: true as const,
      widthPx: 5424,
      heightPx: 5424,
      gridStepDegrees: 10,
      credit: 'Natural Earth',
      layers: [{ id: 'borders' as const, lines: [[0, 0, 100, 100]] }],
    };
    const withMap = client({ getPublicOverlay: vi.fn(() => Promise.resolve(georeferenced)) });
    const first = renderPage(withMap);
    await screen.findByRole('heading', { level: 1, name: 'False colour (FC)' });
    fireEvent.click(screen.getAllByRole('button', { name: /^Open False colour \(FC\), / })[0] ?? first.container);
    const dialog = await screen.findByRole('dialog', { name: 'False colour (FC)' });
    const borders = await within(dialog).findByRole('button', { name: 'Borders', pressed: false });
    expect(vi.mocked(withMap.getPublicOverlay)).toHaveBeenCalledWith(FC.id, ['borders'], 10, expect.anything());
    fireEvent.click(borders);
    expect(within(dialog).getByRole('button', { name: 'Borders', pressed: true })).toBeInTheDocument();
    expect(within(dialog).getByRole('heading', { name: 'Value under the cursor' })).toBeInTheDocument();
    first.unmount();

    const without = client({
      getPublicOverlay: vi.fn(() =>
        Promise.resolve({ id: FC.id, georeferenced: false as const, reason: 'the image has no navigation', credit: 'Natural Earth', layers: [] as const }),
      ),
    });
    renderPage(without);
    await screen.findByRole('heading', { level: 1, name: 'False colour (FC)' });
    fireEvent.click(screen.getAllByRole('button', { name: /^Open False colour \(FC\), / })[0] ?? document.body);
    const plain = await screen.findByRole('dialog', { name: 'False colour (FC)' });
    await waitFor(() => {
      expect(vi.mocked(without.getPublicOverlay)).toHaveBeenCalled();
    });
    expect(within(plain).queryByRole('button', { name: 'Borders' })).not.toBeInTheDocument();
    expect(within(plain).queryByRole('heading', { name: 'Value under the cursor' })).not.toBeInTheDocument();
  });

  it('shows the readout of the values for an image that has a calibration, even without a navigation', async () => {
    const calibration = {
      quantity: 'brightness_temperature' as const,
      name: 'Brightness temperature',
      unit: 'K',
      bitsPerPixel: 8,
      direction: 'decreasing' as const,
      minValue: 180,
      maxValue: 330,
      fillCount: null,
      values: Array.from({ length: 256 }, (_, count) => 330 - count * 0.6),
    };
    const api = client({
      getPublicValues: vi.fn(() => Promise.resolve({ calibration })),
      getPublicOverlay: vi.fn(() =>
        Promise.resolve({ id: FC.id, georeferenced: false as const, reason: 'the image has no navigation', credit: 'Natural Earth', layers: [] as const }),
      ),
    });
    renderPage(api);
    await screen.findByRole('heading', { level: 1, name: 'False colour (FC)' });
    fireEvent.click(screen.getAllByRole('button', { name: /^Open False colour \(FC\), / })[0] ?? document.body);
    const dialog = await screen.findByRole('dialog', { name: 'False colour (FC)' });
    expect(await within(dialog).findByRole('heading', { name: 'Value under the cursor' })).toBeInTheDocument();
    expect(within(dialog).queryByRole('button', { name: 'Borders' })).not.toBeInTheDocument();
    expect(api.getPublicValues).toHaveBeenCalledWith(FC.id, expect.anything());
  });

  it('says the gallery is not available when the station does not share it', async () => {
    const off = new ApiClientError({ kind: 'api', code: 'public.not_found', message: 'Not found', status: 404 });
    renderPage(client({ getPublicGallery: vi.fn(() => Promise.reject(off)) }));
    expect(await screen.findByRole('heading', { name: 'The public gallery is not available' })).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Latest by product' })).not.toBeInTheDocument();
  });

  it('shows the approximate station location only when the gallery publishes it', async () => {
    renderPage(client({ getPublicGallery: vi.fn(() => Promise.resolve({ ...GALLERY, station: { latitude: -23.5, longitude: -46.6 } })) }));
    expect(await screen.findByText('Approximate station location: -23.5°, -46.6°.')).toBeInTheDocument();
  });
});

const ANIMATED: PublicGallery = {
  ...GALLERY,
  products: [...GALLERY.products, { selector: 'animation:false-colour-fc', kind: 'animation', value: 'false-colour-fc', name: 'False colour (FC)' }],
};

function animation(id: string, overrides: Partial<PublicProduct> = {}): PublicProduct {
  return {
    ...product(id, 30, { product: 'animation:false-colour-fc' }),
    kind: 'animation',
    format: 'gif',
    durationMs: 4500,
    frameCount: 12,
    sizeBytes: 3 * 1024 * 1024,
    ...overrides,
  };
}

function reduceMotion(on: boolean) {
  window.matchMedia = vi.fn((query: string) => ({
    matches: on && query.includes('prefers-reduced-motion'),
    media: query,
    addEventListener: vi.fn(),
    removeEventListener: vi.fn(),
  })) as unknown as typeof window.matchMedia;
}

describe('the animations of the public gallery', () => {
  const GIF = animation('c'.repeat(32));
  const MP4 = animation('d'.repeat(32), { format: 'mp4' });

  function animated(items: readonly PublicProduct[]) {
    return client({
      getPublicGallery: vi.fn(() => Promise.resolve(ANIMATED)),
      getPublicLatest: vi.fn(() => Promise.resolve({ items: [FC, IR, ...items] })),
      getPublicProducts: vi.fn((query: { products?: readonly string[] | undefined }) =>
        Promise.resolve(
          query.products?.every((p) => p.startsWith('animation:')) === true
            ? { items, total: items.length, nextCursor: null }
            : { items: [FC, IR], total: 2, nextCursor: null },
        ),
      ),
    });
  }

  it('shows a card with the duration, the frames and the size, loads nothing but its picture, and keeps animations out of the image grid', async () => {
    reduceMotion(false);
    const api = animated([GIF]);
    const { container } = renderPage(api);
    expect(await screen.findByRole('heading', { name: 'Animations' })).toBeInTheDocument();
    expect(screen.getByText('4.5 s · 12 frames · 3.0 MB')).toBeInTheDocument();
    // The chips of the grid are the images'; the grid is asked for images only.
    const chips = within(container.querySelector('.pg-chips') as HTMLElement).getAllByRole('button');
    expect(chips.map((chip) => chip.textContent)).toEqual(['All', 'False colour (FC)', 'Channel 13']);
    await waitFor(() => {
      expect(api.getPublicProducts).toHaveBeenCalledWith(
        expect.objectContaining({ products: ['rule:false-colour-fc', 'channel:13'] }),
        expect.anything(),
      );
    });
    // Nothing of the file loads until the card is opened.
    expect(container.querySelector('video, img[src$="/animation"]')).toBeNull();
    expect(screen.queryByRole('dialog')).toBeNull();
    // The animation is no image card of the "latest" row.
    expect(screen.queryByRole('button', { name: /^Open False colour \(FC\) \(animation\)/ })).toBeNull();
    expect(await accessibilityViolations(container)).toEqual([]);
  });

  it('plays a GIF when the card is opened, offers the download and closes it again', async () => {
    reduceMotion(false);
    const { container } = renderPage(animated([GIF]));
    fireEvent.click(await screen.findByRole('button', { name: /^Play the animation of False colour \(FC\) \(animation\)/ }));
    const player = container.querySelector('img.pg-anim-media');
    expect(player).toHaveAttribute('src', `/api/v1/public/gallery/products/${GIF.id}/animation`);
    const card = container.querySelector('.pg-anim') as HTMLElement;
    expect(within(card).getByRole('link', { name: 'Download' })).toHaveAttribute('href', `/api/v1/public/gallery/products/${GIF.id}/download`);
    fireEvent.click(within(card).getByRole('button', { name: 'Close' }));
    expect(container.querySelector('img.pg-anim-media')).toBeNull();
  });

  it('plays an MP4 in a video with controls, started by itself only without reduced motion', async () => {
    reduceMotion(false);
    const first = renderPage(animated([MP4]));
    fireEvent.click(await screen.findByRole('button', { name: /^Play the animation of/ }));
    const video = first.container.querySelector('video');
    expect(video).not.toBeNull();
    expect(video).toHaveAttribute('src', `/api/v1/public/gallery/products/${MP4.id}/animation`);
    expect(video?.controls).toBe(true);
    expect(video?.autoplay).toBe(true);
    first.unmount();

    reduceMotion(true);
    const second = renderPage(animated([MP4]));
    fireEvent.click(await screen.findByRole('button', { name: /^Play the animation of/ }));
    expect(second.container.querySelector('video')?.autoplay).toBe(false);
  });

  it('waits for an explicit play of a GIF when the visitor asked for less motion', async () => {
    reduceMotion(true);
    const { container } = renderPage(animated([GIF]));
    fireEvent.click(await screen.findByRole('button', { name: /^Play the animation of/ }));
    expect(container.querySelector('img.pg-anim-media')).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: /^Play the animation of/ }));
    expect(container.querySelector('img.pg-anim-media')).not.toBeNull();
  });

  it('shows no animations section when none is published or none exists yet', async () => {
    reduceMotion(false);
    renderPage(client());
    await screen.findByText('2 images');
    expect(screen.queryByRole('heading', { name: 'Animations' })).toBeNull();
    cleanup();
    renderPage(animated([]));
    await screen.findByText('2 images');
    expect(screen.queryByRole('heading', { name: 'Animations' })).toBeNull();
  });
});

describe('the public gallery helpers', () => {
  it('reads and writes the shapes of the public routes', () => {
    expect(isPublicGallery(GALLERY)).toBe(true);
    expect(isPublicGallery({ ...GALLERY, products: [{ selector: 'x', kind: 'other', value: 'x' }] })).toBe(false);
    expect(isPublicProductList({ items: [FC], total: 1, nextCursor: null })).toBe(true);
    expect(isPublicProductList({ items: [{ ...FC, time: 3 }], total: 1, nextCursor: null })).toBe(false);
    expect(publicProductQuery({ products: ['rule:a', 'channel:13'], regions: ['Full Disk'], limit: 48 })).toBe(
      'product=rule%3Aa&product=channel%3A13&region=Full+Disk&limit=48',
    );
    expect(publicTileUrl('id', 2, 1, 0)).toBe('/api/v1/public/gallery/products/id/tiles/2/1/0');
    expect(() => publicTileUrl('id', -1, 0, 0)).toThrow(RangeError);
    expect(parseSelector('rule:false-colour-fc')).toEqual({ kind: 'rule', value: 'false-colour-fc' });
    expect(parseSelector('other:x')).toBeNull();
    expect(parseSelector('animation:fc')).toEqual({ kind: 'animation', value: 'fc' });
    expect(publicAnimationUrl('id')).toBe('/api/v1/public/gallery/products/id/animation');
    const animated = { ...FC, kind: 'animation', format: 'gif', durationMs: 4000, frameCount: 8, sizeBytes: 10 };
    expect(isPublicProductList({ items: [animated], total: 1, nextCursor: null })).toBe(true);
    expect(isPublicProductList({ items: [{ ...animated, kind: 'video' }], total: 1, nextCursor: null })).toBe(false);
    expect(isPublicProductList({ items: [{ ...animated, frameCount: '8' }], total: 1, nextCursor: null })).toBe(false);
  });

  it('names times, periods and the full disk', () => {
    const t = ((key: string, values?: Readonly<Record<string, string | number>>) => `${key}:${String(values?.['count'] ?? '')}`) as never;
    expect(ago(new Date(NOW - 30_000).toISOString(), NOW, t)).toBe('publicGallery.justNow:');
    expect(ago(new Date(NOW - 5 * 60_000).toISOString(), NOW, t)).toBe('publicGallery.minutesAgo:5');
    expect(ago(new Date(NOW - 3 * 3_600_000).toISOString(), NOW, t)).toBe('publicGallery.hoursAgo:3');
    expect(periodChoices(7)).toEqual([1, 3, 7]);
    expect(periodChoices(2)).toEqual([1, 2]);
    expect(periodChoices(30)).toEqual([1, 3, 7, 30]);
    expect(autoPeriod([1, 3, 7], NOW - 3_600_000, NOW)).toBe(1);
    expect(autoPeriod([1, 3, 7], NOW - 2 * 86_400_000, NOW)).toBe(3);
    expect(autoPeriod([1, 3, 7], NOW - 30 * 86_400_000, NOW)).toBe(7);
    expect(autoPeriod([1, 3, 7], 0, NOW)).toBe(1);
    expect(isFullDisk('Full Disk')).toBe(true);
    expect(isFullDisk('FD')).toBe(true);
    expect(isFullDisk('Mesoscale 1')).toBe(false);
  });

  it('marks a product by its kind and gives it a short code only when it has one', () => {
    expect(['rule:fc', 'rule:ch13-enhanced', 'rule:ch09-enhanced', 'rule:l2-rrqpe', 'channel:13', 'title:EMWIN'].map(lookOf)).toEqual([
      'composite',
      'infrared',
      'water-vapour',
      'rain',
      'grey',
      'grey',
    ]);
    const code = (selector: string, satellite = 'goes-19') => shortName({ ...FC, product: selector, satellite }, 'Full name');
    expect(['rule:fc', 'rule:ch13-enhanced', 'rule:l2-rrqpe', 'channel:02', 'channel:5', 'channel:09'].map((selector) => code(selector))).toEqual([
      'FC',
      'IR13',
      'RRQPE',
      'VIS02',
      'NIR05',
      'WV09',
    ]);
    expect(code('channel:3', 'meteor-m2-4')).toBe('CH3');
    expect(code('rule:usrg-geocolor')).toBe('Full name');
    expect(code('title:Chart')).toBe('Full name');
  });

  it('names the regions it knows and keeps the others', () => {
    const t = ((key: string, values?: Readonly<Record<string, string | number>>) => `${key}:${String(values?.['number'] ?? '')}`) as never;
    expect(['Full Disk', 'FD', 'M1', 'Mesoscale 2', 'Northern Hemisphere'].map((region) => regionName(region, t))).toEqual([
      'publicGallery.fullDisk:',
      'publicGallery.fullDisk:',
      'publicGallery.mesoscale:1',
      'publicGallery.mesoscale:2',
      'Northern Hemisphere',
    ]);
  });
});
