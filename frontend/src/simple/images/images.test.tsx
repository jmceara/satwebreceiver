// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { useMemo, useState } from 'react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import type { ProductItem } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { GOES_19 } from '../../test/simpleSetupFixtures';
import { SimpleLayerContext, type SimpleLayer } from '../layerContext';
import type { SimpleSignal } from '../reception';
import { StationContext, type Station } from '../useStation';
import { FirstPicturePage } from './FirstPicturePage';
import { ImagesPage } from './ImagesPage';
import { clockOf, dayRange, daysLeft, hasBothParts, isNight, missingBetween } from './pictures';

/** 14:08 on the clock of the computer that runs the tests. */
const NOW = new Date(2026, 11, 24, 14, 8).getTime();
const at = (hours: number, day = 24) => new Date(2026, 11, day, Math.floor(hours), (hours % 1) * 60).toISOString();

const picture = (time: string, more: Partial<ProductItem> = {}): ProductItem =>
  ({
    id: `p-${time}`,
    satellite: 'goes-19',
    channel: null,
    // As the files of the broadcast name it.
    region: 'FD',
    productType: 'enhanced',
    status: 'complete',
    media: 'image',
    time,
    rule: 'usrg-geocolor',
    sizeBytes: 49e6,
    indexedAt: new Date(NOW - 8 * 60_000).toISOString(),
    ...more,
  }) as ProductItem;
const hours = (from: number, to: number) => Array.from({ length: (to - from) * 2 + 1 }, (_, index) => picture(at(from + index / 2)));

interface Options {
  readonly pictures?: readonly ProductItem[];
  readonly files?: readonly ProductItem[];
  readonly signal?: SimpleSignal;
  readonly lostAt?: number | null;
  readonly disk?: number;
  readonly colour?: boolean;
  readonly path?: string;
  readonly jobs?: boolean;
}

function open({ pictures = hours(6, 14), files = [], signal = 'good', lostAt = null, disk = 30, colour = true, path = '/simple', jobs = true }: Options = {}) {
  const stored = [...pictures];
  let arrived: (() => void) | null = null;
  let enhanced = colour;
  const api = {
    getProducts: vi.fn((query: { rule?: readonly string[]; type?: readonly string[]; region?: readonly string[]; satellite?: readonly string[]; from?: string; to?: string; limit: number }) => {
      const items = (query.rule === undefined ? [...files] : stored)
        .filter(({ satellite }) => query.satellite === undefined || query.satellite.includes(satellite ?? ''))
        .filter(({ productType }) => query.type === undefined || query.type.includes(productType))
        .filter(({ region }) => query.region === undefined || query.region.includes(region ?? ''))
        .filter(({ time }) => (query.from === undefined || time >= query.from) && (query.to === undefined || time < query.to))
        .sort((a, b) => b.time.localeCompare(a.time))
        .slice(0, query.limit);
      return Promise.resolve({ items, total: items.length, offset: 0, limit: query.limit, nextCursor: null });
    }),
    getSatellites: () => Promise.resolve({ profiles: [GOES_19] }),
    getMonitorSnapshot: () =>
      Promise.resolve({
        measurements: [
          { name: 'storage.volume0_used_percent', value: disk, thresholds: { warning: 85, error: 95 } },
          { name: 'storage.volume0_available_bytes', value: 3.6e9, thresholds: null },
        ],
      }),
    getConfig: () => Promise.resolve({ revision: 'r', restartPending: [], settings: { images: { enhancedProducts: enhanced, discardIncomplete: false } } }),
    saveConfigSection: vi.fn(() => {
      enhanced = true;
      return Promise.resolve({ revision: 's' });
    }),
    getAnimationCapabilities: () =>
      Promise.resolve({ gif: true, mp4: { state: 'unsupported' }, limits: { fps: { min: 1, max: 30 }, maxSide: { min: 256, max: 2048 }, maxFrames: 10 } }),
    createAnimationExport: vi.fn(() => (jobs ? Promise.resolve({ id: 'j', state: 'running', format: 'gif', framesDone: 3, framesTotal: 10, productId: null, error: null }) : Promise.reject(new Error('no')))),
    getAnimationExport: () => Promise.resolve({ id: 'j', state: 'running', format: 'gif', framesDone: 4, framesTotal: 10, productId: null, error: null }),
  };
  const station = {
    services: {
      api,
      socket: {
        subscribe: (channel: string, _guard: unknown, { onEvent }: { onEvent: () => void }) => {
          if (channel === 'products.indexed') arrived = onEvent;
          return () => undefined;
        },
      },
    },
    signal,
    lostAt,
    reception: { satellite: 'goes-19' },
  } as unknown as Station;
  const router = createMemoryRouter(
    [
      { path: '/simple', element: <ImagesPage /> },
      { path: '/simple/first-picture', element: <FirstPicturePage /> },
      { path: '*', element: <p>elsewhere</p> },
    ],
    { initialEntries: [path] },
  );
  function Frame() {
    const [host, setHost] = useState<HTMLElement | null>(null);
    const layer = useMemo<SimpleLayer>(() => ({ host, cover: () => undefined, uncover: () => undefined, say: () => undefined }), [host]);
    return (
      <SimpleLayerContext.Provider value={layer}>
        <div className="sm-app" ref={setHost}>
          <main>
            <RouterProvider router={router} />
          </main>
        </div>
      </SimpleLayerContext.Provider>
    );
  }
  render(
    <TestProviders language="en">
      <StationContext.Provider value={station}>
        <Frame />
      </StationContext.Provider>
    </TestProviders>,
  );
  const arrive = (item: ProductItem) => {
    stored.push(item);
    vi.setSystemTime(NOW + 2_000);
    act(() => {
      arrived?.();
    });
  };
  return { api, router, arrive };
}

const title = (name: string | RegExp) => screen.findByRole('heading', { level: 1, name });
const times = () => [...document.querySelectorAll('.sm-thumb')].map((thumb) => thumb.textContent);

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['Date'] });
  vi.setSystemTime(NOW);
  vi.stubGlobal('fetch', vi.fn(() => Promise.resolve(new Response('x'))));
  vi.stubGlobal('createImageBitmap', () => Promise.resolve({ width: 4, height: 4, close: () => undefined }));
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockReturnValue(null);
});
afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
  vi.restoreAllMocks();
  Reflect.deleteProperty(navigator, 'share');
  Reflect.deleteProperty(navigator, 'canShare');
});

describe('the pictures', () => {
  it('count the days of the viewer, the missing ones and the space', () => {
    expect(Date.parse(dayRange(NOW, 'today').from)).toBe(new Date(2026, 11, 24).getTime());
    expect(dayRange(NOW, 'yesterday').to).toBe(dayRange(NOW, 'today').from);
    expect(clockOf(at(9.5))).toBe('09:30');
    expect(missingBetween(at(9), at(9.5))).toBe(0);
    // A scan that starts some minutes late is not a missing one.
    expect(missingBetween(at(9), new Date(Date.parse(at(9.5)) + 8 * 60_000).toISOString())).toBe(0);
    expect(missingBetween(at(9), at(11))).toBe(3);
    expect(daysLeft(5e9, 2.4e9)).toBe(2);
    expect(daysLeft(null, 2.4e9)).toBeNull();
  });

  it('are of the night by the sun under the satellite', () => {
    expect(isNight('2026-12-24T17:00:00Z', -75)).toBe(false);
    expect(isNight('2026-12-24T03:00:00Z', -75)).toBe(true);
    expect(isNight('2026-12-24T03:00:00Z', 140.7)).toBe(false);
  });

  it('can be made once both parts of one scan are complete', () => {
    const part = (channel: string, time: string, status = 'complete') => picture(time, { channel, status: status as ProductItem['status'] });
    expect(hasBothParts([part('02', at(9)), part('13', at(9))])).toBe(true);
    expect(hasBothParts([part('VIS', at(9)), part('IR1', at(9))])).toBe(true);
    expect(hasBothParts([part('2', at(9)), part('13', at(9.5))])).toBe(false);
    expect(hasBothParts([part('2', at(9), 'incomplete'), part('13', at(9))])).toBe(false);
  });
});

describe('Images', () => {
  it('shows the newest picture and the hours before it, and the rest of the day when asked', async () => {
    open();
    expect(await title('The Earth now')).toBeInTheDocument();
    expect(screen.getByText('Picture from 14:00, arrived 8 minutes ago.')).toBeInTheDocument();
    expect(times()).toHaveLength(12);
    expect(times()[0]).toBe('13:30');
    expect(screen.getByRole('link', { name: 'Download' })).toHaveAttribute('href', `/api/v1/products/${encodeURIComponent(`p-${at(14)}`)}/download`);
    fireEvent.click(screen.getByRole('button', { name: 'Show all 16' }));
    expect(times().at(-1)).toBe('06:00');
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('shows a gap as a gap, in the list and in the day in motion', async () => {
    open({ pictures: [picture(at(9)), picture(at(9.5)), picture(at(11.5)), picture(at(14))] });
    expect(await screen.findByText('3 pictures did not arrive between 09:30 and 11:30.')).toBeInTheDocument();
    expect(screen.getByText('4 pictures did not arrive between 11:30 and 14:00.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Watch in motion' }));
    expect(await screen.findByText('One picture every 30 minutes. 7 did not arrive.')).toBeInTheDocument();
  });

  it('shows yesterday, and says when a day has none', async () => {
    open({ pictures: [picture(at(20, 23)), picture(at(14))] });
    expect(await screen.findByText('No earlier picture on this day.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Yesterday' }));
    await waitFor(() => {
      expect(times()).toEqual(['20:00']);
    });
  });

  it('shows a new picture by itself', async () => {
    const { arrive } = open();
    await title('The Earth now');
    arrive(picture(at(14.5), { indexedAt: new Date(NOW).toISOString() }));
    expect(await screen.findByText('Picture from 14:30, just arrived.', undefined, { timeout: 4_000 })).toBeInTheDocument();
  });

  it('shows the satellite chosen, not a newer picture of the one it relays', async () => {
    open({ pictures: [picture(at(13)), picture(at(14), { satellite: 'goes-18' })] });
    expect(await screen.findByText('Picture from 13:00, arrived 8 minutes ago.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: '14:00' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Full screen' }));
    expect(screen.getByText('Tap to zoom · NOAA GOES-19')).toBeInTheDocument();
  });

  it('shows what there is while the satellite chosen has none', async () => {
    open({ pictures: [picture(at(14), { satellite: 'himawari-9' })] });
    expect(await title('The Earth now')).toBeInTheDocument();
  });

  it('leaves out the animation that the rule makes of its pictures', async () => {
    open({ pictures: [picture(at(13)), picture(at(13.5)), picture(at(14), { id: 'gif', productType: 'animation', format: 'gif' })] });
    expect(await screen.findByText('Picture from 13:30, arrived 8 minutes ago.')).toBeInTheDocument();
    expect(times()).toEqual(['13:00']);
  });

  it('shows a scan that was coloured twice once', async () => {
    open({ pictures: [picture(at(13)), picture(at(13), { id: 'again' }), picture(at(14))] });
    await title('The Earth now');
    expect(times()).toEqual(['13:00']);
  });

  it('draws the sun or the moon beside each hour', async () => {
    open({ pictures: hours(6, 14) });
    await title('The Earth now');
    await waitFor(() => {
      expect(document.querySelectorAll('.sm-thumb svg')).toHaveLength(12);
    });
  });

  it('takes the whole Earth by either of its names, and nothing else', async () => {
    open({ pictures: [picture(at(12), { region: 'Full Disk' }), picture(at(13), { region: 'M1' }), picture(at(14))] });
    await title('The Earth now');
    expect(times()).toEqual(['12:00']);
  });

  it('says what stopped the pictures', async () => {
    open({ signal: 'none', lostAt: new Date(2026, 11, 24, 13, 41).getTime(), pictures: hours(6, 13.5) });
    expect(await title('The Earth at 13:30')).toBeInTheDocument();
    expect(screen.getByText('No signal since 13:41')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'See the antenna' })).toHaveAttribute('href', '/simple/antenna');
  });

  it('claims no hour for a signal it did not see go away', async () => {
    open({ signal: 'none' });
    expect(await screen.findByText('No signal now')).toBeInTheDocument();
  });

  it('says that the receiver was unplugged and that the disk is almost full', async () => {
    open({ signal: 'unplugged', disk: 96 });
    expect(await screen.findByText('The receiver was unplugged')).toBeInTheDocument();
    expect(screen.queryByText('The disk is almost full')).toBeNull();
  });

  it('says how much still fits on the disk', async () => {
    open({ disk: 96 });
    // 3.6 GB free and 49 MB every half hour.
    expect(await screen.findByText(/There is room for about one more day of pictures/)).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Free up space' })).toHaveAttribute('href', '/simple/settings');
  });

  it('does not call an old picture new, even with a good signal', async () => {
    open({ pictures: [picture(at(9))] });
    expect(await title('The Earth at 09:00')).toBeInTheDocument();
  });
});

describe('the full screen', () => {
  it('goes through the pictures of the day and closes', async () => {
    open();
    fireEvent.click(await screen.findByRole('button', { name: 'Full screen' }));
    const viewer = within(screen.getByRole('dialog', { name: 'Full-screen picture' }));
    expect(viewer.getByText('Today, 14:00')).toBeInTheDocument();
    expect(viewer.getByRole('button', { name: 'Next picture' })).toBeDisabled();
    fireEvent.click(viewer.getByRole('button', { name: 'Previous picture' }));
    expect(viewer.getByText('Today, 13:30')).toBeInTheDocument();
    fireEvent.click(viewer.getByRole('button', { name: 'Zoom in' }));
    expect(viewer.getByRole('button', { name: 'See the whole Earth' })).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
    fireEvent.keyDown(screen.getByRole('dialog'), { key: 'Escape' });
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('the download on a telephone', () => {
  const phone = (answer: () => Response) => {
    vi.stubGlobal('matchMedia', (query: string) => ({
      matches: query.includes('coarse'),
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    }));
    const fetched = vi.fn<(address: string, init?: RequestInit) => Promise<Response>>(() => Promise.resolve(answer()));
    vi.stubGlobal('fetch', fetched);
    return fetched;
  };
  const sized = (bytes: number) => new Response(null, { headers: { 'content-length': String(bytes) } });
  const path = `/api/v1/products/${encodeURIComponent(`p-${at(14)}`)}`;

  it('is the smaller picture, with both sizes and the original beside it', async () => {
    const fetched = phone(() => sized(1.23e6));
    open();
    expect(await screen.findByText('Smaller picture, 1.2 MB.')).toBeInTheDocument();
    expect(fetched.mock.calls[0]?.[1]?.method).toBe('HEAD');
    const download = screen.getByRole('link', { name: 'Download' });
    expect(download).toHaveAttribute('href', `${path}/preview`);
    expect(download).toHaveAttribute('download', 'earth-2026-12-24-1400.jpg');
    expect(screen.getByRole('link', { name: 'Download the original, 49 MB' })).toHaveAttribute('href', `${path}/download`);
    fireEvent.click(screen.getByRole('button', { name: 'Full screen' }));
    const viewer = within(screen.getByRole('dialog'));
    expect(await viewer.findByRole('link', { name: 'Download the original, 49 MB' })).toBeInTheDocument();
    expect(viewer.getByRole('link', { name: 'Download' })).toHaveAttribute('href', `${path}/preview`);
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('waits while the station makes the smaller picture', async () => {
    phone(() => new Response(null, { status: 503 }));
    open();
    expect(await screen.findByRole('button', { name: 'Download' })).toBeDisabled();
    expect(screen.queryByText(/Smaller picture/)).toBeNull();
  });

  it('is the original when the station has no smaller one', async () => {
    phone(() => new Response(null, { status: 422 }));
    open();
    expect(await screen.findByRole('link', { name: 'Download' })).toHaveAttribute('href', `${path}/download`);
    expect(screen.queryByText(/original/)).toBeNull();
  });
});

describe('sharing', () => {
  it('uses the menu of the device where the browser has it', async () => {
    const share = vi.fn<(data: ShareData) => Promise<void>>(() => Promise.resolve());
    Object.assign(navigator, { share, canShare: () => true });
    vi.spyOn(HTMLCanvasElement.prototype, 'toBlob').mockImplementation((done) => {
      done(new Blob(['j'], { type: 'image/jpeg' }));
    });
    open();
    fireEvent.click(await screen.findByRole('button', { name: 'Share' }));
    const send = await screen.findByRole('button', { name: 'Choose who to send it to' });
    await waitFor(() => {
      expect(send).toBeEnabled();
    });
    fireEvent.click(send);
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(share.mock.calls[0]?.[0].files?.[0]?.name).toBe('earth-2026-12-24-1400.jpg');
    expect(Object.keys(share.mock.calls[0]?.[0] ?? {})).toEqual(['files']);
  });

  it('downloads where it has not', async () => {
    open();
    fireEvent.click(await screen.findByRole('button', { name: 'Share' }));
    const sheet = within(screen.getByRole('dialog'));
    expect(sheet.queryByRole('button', { name: 'Choose who to send it to' })).toBeNull();
    expect(sheet.getByRole('link', { name: 'Download' })).toHaveAttribute('href', expect.stringContaining('/download'));
    expect(sheet.getByText(/cannot send pictures from this address/)).toBeInTheDocument();
  });
});

describe('the day in motion', () => {
  it('plays, stops at the hour chosen and goes back', async () => {
    const { api } = open();
    fireEvent.click(await screen.findByRole('button', { name: 'Watch in motion' }));
    await screen.findByRole('slider');
    expect(await title('Today so far')).toBeInTheDocument();
    fireEvent.change(await screen.findByRole('slider', { name: 'Time of the picture' }), { target: { value: '4' } });
    expect(screen.getByRole('slider')).toHaveAttribute('aria-valuetext', '08:00');
    expect(screen.getByRole('button', { name: 'Play' })).toBeInTheDocument();
    const video = screen.getByRole('button', { name: 'Download video' });
    await waitFor(() => {
      expect(video).toBeEnabled();
    });
    fireEvent.click(video);
    expect(await screen.findByText('Making: 3 of 10')).toBeInTheDocument();
    // The server takes ten pictures at most: the newest ten.
    const [[request]] = api.createAnimationExport.mock.calls as unknown as [[{ frameIds: string[]; format: string; series: { from: string } }]];
    expect(request.frameIds).toHaveLength(10);
    expect(request.frameIds.at(-1)).toBe(`p-${at(14)}`);
    expect(request.format).toBe('gif');
    fireEvent.click(screen.getByRole('button', { name: 'Back to the newest picture' }));
    expect(await title('The Earth now')).toBeInTheDocument();
  });

  it('says when the video could not be made', async () => {
    open({ jobs: false });
    fireEvent.click(await screen.findByRole('button', { name: 'Watch in motion' }));
    const video = await screen.findByRole('button', { name: 'Download video' });
    await waitFor(() => {
      expect(video).toBeEnabled();
    });
    fireEvent.click(video);
    expect(await screen.findByText('The video could not be made. Try again in a while.')).toBeInTheDocument();
  });
});

describe('the period of the animation', () => {
  it('goes from today to everything stored, naming the day of each picture', async () => {
    const { api } = open({ pictures: [picture(at(9, 23)), picture(at(10, 23)), picture(at(13.5)), picture(at(14))] });
    fireEvent.click(await screen.findByRole('button', { name: 'Watch in motion' }));
    expect(await screen.findByRole('slider')).toHaveAttribute('max', '1');
    fireEvent.click(within(screen.getByRole('group', { name: 'Period of the animation' })).getByRole('button', { name: 'Everything stored' }));
    await waitFor(() => {
      expect(screen.getByRole('slider')).toHaveAttribute('max', '3');
    });
    expect(screen.getByRole('slider').getAttribute('aria-valuetext')).toMatch(/^\d\d\/\d\d \d\d:\d\d$/);
    expect(api.getProducts.mock.calls.some(([query]) => query.from === undefined && query.limit === 100)).toBe(true);
  });
});

describe('before the first picture', () => {
  const now = () => document.querySelector('.sm-stage-now b')?.textContent;

  it('says the step the station is at, by what it received', async () => {
    const both = [picture(at(13.5), { channel: '02', rule: undefined }), picture(at(13.5), { channel: '13', rule: undefined })];
    open({ pictures: [], files: both });
    expect(await title('Your first picture is on its way')).toBeInTheDocument();
    await waitFor(() => {
      expect(now()).toBe('Making the first picture');
    });
    expect(screen.queryByRole('img')).toBeNull();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('asks to point the antenna without a signal', async () => {
    open({ pictures: [], signal: 'none' });
    expect(await title('The antenna is not pointed yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Point the antenna' })).toHaveAttribute('href', '/simple/antenna/align');
    expect(screen.queryByText('No signal now')).toBeNull();
  });

  it('promises no picture while the receiver is unplugged', async () => {
    open({ pictures: [], signal: 'unplugged' });
    expect(await title('No picture yet')).toBeInTheDocument();
    expect(screen.getByText('The receiver was unplugged')).toBeInTheDocument();
    expect(document.querySelector('.sm-stages')).toBeNull();
  });

  it('says that the colour pictures are off, and turns them on', async () => {
    const { api } = open({ pictures: [], colour: false });
    fireEvent.click(await screen.findByRole('button', { name: 'Turn them on' }));
    await waitFor(() => {
      expect(screen.queryByText('The colour pictures are turned off')).toBeNull();
    });
    expect(api.saveConfigSection).toHaveBeenCalledWith('images', { enhancedProducts: true, discardIncomplete: false }, 'r');
  });

  it('waits at the end of the first run and opens Images when the picture arrives', async () => {
    const { arrive, router } = open({ pictures: [], path: '/simple/first-picture' });
    expect(await title('Done, now just wait')).toBeInTheDocument();
    expect(now()).toBe('Receiving');
    arrive(picture(at(14)));
    await waitFor(
      () => {
        expect(router.state.location.pathname).toBe('/simple');
      },
      { timeout: 4_000 },
    );
  });

  it('remembers that the antenna was left for later', async () => {
    open({ pictures: [], signal: 'none', path: '/simple/first-picture?later=1' });
    expect(await title('Only the antenna is left')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Point the antenna now' })).toHaveAttribute('href', '/simple/antenna/align?first=1');
  });
});
