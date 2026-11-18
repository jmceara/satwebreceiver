// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import type { ProductFacets, ProductItem, ProductList } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { ImageGalleryPage } from './ImageGalleryPage';
import type { GalleryServices } from './useGallery';

// Synthetic products of the shape of GET /api/v1/products; no real station data.
function item(n: number): ProductItem {
  return {
    id: n.toString(16).padStart(32, '0'),
    satellite: 'goes-19',
    channel: `C${String(n).padStart(2, '0')}`,
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: `2026-11-14T12:${String(n % 60).padStart(2, '0')}:00.000Z`,
    timeFromReception: false,
    widthPx: 5424,
    heightPx: 5424,
    bitDepth: 16,
    reception: 'goes19',
    sizeBytes: 1_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
  };
}

const NO_FACETS: ProductFacets = {
  satellite: { values: [], truncated: false },
  channel: { values: [], truncated: false },
  region: { values: [], truncated: false },
  type: { values: [], truncated: false },
  format: { values: [], truncated: false },
  status: { values: [], truncated: false },
  earliest: null,
  latest: null,
};

const TOTAL = 120;

function services(): GalleryServices {
  const getProducts = vi.fn<GalleryServices['api']['getProducts']>((query) => {
    const items = Array.from({ length: Math.max(0, Math.min(query.limit, TOTAL - query.offset)) }, (_, index) => item(TOTAL - query.offset - index));
    const list: ProductList = { items, total: TOTAL, offset: query.offset, limit: query.limit, nextCursor: null };
    return Promise.resolve(list);
  });
  return {
    api: { getProducts, getProductFacets: () => Promise.resolve(NO_FACETS) },
    socket: { subscribe: () => () => undefined },
  };
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 8; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

async function open(address = '/image-gallery') {
  const router = createMemoryRouter(
    [{ path: '/image-gallery', element: <ImageGalleryPage services={services()} /> }, { path: '*', element: <p>elsewhere</p> }],
    { initialEntries: [address] },
  );
  render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  await settle();
  return router;
}

const boxes = () => screen.getAllByRole<HTMLInputElement>('checkbox', { name: /^Select for comparison/ });
const enter = async () => {
  await userEvent.click(screen.getByRole('button', { name: 'Select to compare' }));
};

describe('the gallery selection for the comparison', () => {
  it('has no boxes until the selection mode is on, and the Compare action needs exactly two', async () => {
    await open();
    expect(screen.queryAllByRole('checkbox', { name: /^Select for comparison/ })).toHaveLength(0);
    await enter();
    expect(screen.getByRole('button', { name: 'Select to compare' }).getAttribute('aria-pressed')).toBe('true');
    const bar = screen.getByRole('region', { name: 'Images selected for comparison' });
    expect(within(bar).getByText('0 of 2 selected')).toBeTruthy();
    expect((within(bar).getByRole<HTMLButtonElement>('button', { name: 'Compare' })).disabled).toBe(true);
    await userEvent.click(boxes()[0] as HTMLElement);
    expect(within(bar).getByText('1 of 2 selected')).toBeTruthy();
    expect((within(bar).getByRole<HTMLButtonElement>('button', { name: 'Compare' })).disabled).toBe(true);
    await userEvent.click(boxes()[1] as HTMLElement);
    const compare = within(bar).getByRole('link', { name: 'Compare' });
    const params = new URLSearchParams(compare.getAttribute('href')?.split('?')[1] ?? '');
    expect(params.get('a')).toBe(item(120).id);
    expect(params.get('b')).toBe(item(119).id);
  });

  it('refuses a third image and says so; unmarking one frees a place', async () => {
    await open();
    await enter();
    const all = boxes();
    await userEvent.click(all[0] as HTMLElement);
    await userEvent.click(all[1] as HTMLElement);
    const bar = screen.getByRole('region', { name: 'Images selected for comparison' });
    expect(within(bar).getByText('Two images are selected. Clear one to choose another.')).toBeTruthy();
    expect(boxes()[2]?.disabled).toBe(true);
    // The marked ones stay enabled, so they can be unmarked by keyboard.
    expect(boxes()[0]?.disabled).toBe(false);
    await userEvent.click(boxes()[0] as HTMLElement);
    expect(boxes()[2]?.disabled).toBe(false);
    await userEvent.click(boxes()[2] as HTMLElement);
    expect(within(bar).getByText('2 of 2 selected')).toBeTruthy();
  });

  it('keeps the marks across pages and clears them only on request', async () => {
    const router = await open('/image-gallery?size=24');
    await enter();
    await userEvent.click(boxes()[0] as HTMLElement);
    await userEvent.click(screen.getByRole('button', { name: 'Next page' }));
    await settle();
    expect(router.state.location.search).toContain('page=2');
    const bar = screen.getByRole('region', { name: 'Images selected for comparison' });
    expect(within(bar).getByText('1 of 2 selected')).toBeTruthy();
    await userEvent.click(boxes()[0] as HTMLElement);
    const link = within(bar).getByRole('link', { name: 'Compare' });
    // The comparison leads back to page 2 of this gallery view.
    expect(link.getAttribute('href')).toContain('page=2');
    expect(link.getAttribute('href')).toContain('size=24');
    await userEvent.click(within(bar).getByRole('button', { name: 'Clear selection' }));
    expect(within(bar).getByText('0 of 2 selected')).toBeTruthy();
    expect(boxes().every((box) => !box.checked)).toBe(true);
  });

  it('forgets the marks when the mode is left', async () => {
    await open();
    await enter();
    await userEvent.click(boxes()[0] as HTMLElement);
    await enter();
    expect(screen.queryByRole('region', { name: 'Images selected for comparison' })).toBeNull();
    await enter();
    expect(within(screen.getByRole('region', { name: 'Images selected for comparison' })).getByText('0 of 2 selected')).toBeTruthy();
  });

  it('is accessible in selection mode', async () => {
    await open();
    await enter();
    await userEvent.click(boxes()[0] as HTMLElement);
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });
});
