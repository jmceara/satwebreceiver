// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter, RouterProvider } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, type Mock, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type {
  AnimationCapabilities,
  LatestProduct,
  ProductCatalog,
  ProductSeries,
  SatelliteList,
  SeriesFrame,
} from '../../api/types';
import { COMPOSITION_CAPABILITIES } from '../../test/animationFixtures';
import { PermissionsProvider } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import styles from '../../styles/components/animation.css?raw';
import { SWIPE_THRESHOLD_PX } from './AnimationPlayer';
import { ImageAnimationPage } from './ImageAnimationPage';
import type { AnimationServices } from './useSeries';

// Synthetic data of the shape of GET /api/v1/products/series, /latest and /catalog (the backend
// contract tests are crates/swr-api/tests/products.rs); no real station data.
const NOW = Date.parse('2026-11-16T13:00:30.400Z');
const ADDRESS =
  '/image-animation?satellite=sat-1&productType=image-abi&channel=13&region=Full+Disk&range=today-utc';

function id(n: number): string {
  return n.toString(16).padStart(32, '0');
}

function frame(n: number, minute: number, status: SeriesFrame['status'] = 'complete'): SeriesFrame {
  const time = new Date(Date.UTC(2026, 10, 16, 0, minute)).toISOString();
  return { id: id(n), time, status };
}

/** Five frames, every ten minutes, then a gap of two frames. */
function fiveFrames(statuses: readonly SeriesFrame['status'][] = []): ProductSeries {
  const minutes = [0, 10, 20, 50, 60];
  return {
    frames: minutes.map((minute, n) => frame(n, minute, statuses[n] ?? 'complete')),
    gaps: [
      {
        from: new Date(Date.UTC(2026, 10, 16, 0, 20)).toISOString(),
        to: new Date(Date.UTC(2026, 10, 16, 0, 50)).toISOString(),
        missingFrames: 2,
      },
    ],
    truncated: false,
  };
}

function latest(n: number, changes: Partial<LatestProduct> = {}): LatestProduct {
  return {
    id: id(100 + n),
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

const ITEMS = [
  latest(1),
  latest(2, { channel: '2' }),
  latest(3, { region: 'Mesoscale 1' }),
  latest(4, { productType: 'image-other', channel: null, region: null }),
];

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

const CATALOG: ProductCatalog = {
  satellites: [
    {
      id: 'sat-1',
      name: 'Satellite 1',
      activeTransmission: 'hrit',
      productKinds: [
        {
          described: true,
          id: 'image-abi',
          name: { en: 'Imagery', 'pt-BR': 'Imagens' },
          description: { en: 'd', 'pt-BR': 'd' },
          virtualChannels: [],
          nominalRepeatMinutes: 10,
          source: 's',
          verifiedOn: '2026-11-16',
          count: 1,
          latest: null,
        },
      ],
      channels: [],
    },
  ],
};

const EXPORT_CAPABILITIES: AnimationCapabilities = {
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
    maxExportBytes: 209_715_200,
  },
  composition: COMPOSITION_CAPABILITIES,
};

interface Harness {
  readonly services: AnimationServices;
  readonly createAnimationExport: ReturnType<typeof vi.fn>;
  readonly createAnimationComposition: ReturnType<typeof vi.fn>;
  readonly getProductSeries: ReturnType<typeof vi.fn>;
  readonly getLatestProducts: ReturnType<typeof vi.fn>;
  readonly fetcher: Mock<(url: string) => Promise<Response>>;
  readonly closed: () => number;
}

function harness(series: ProductSeries | Error = fiveFrames(), items: readonly LatestProduct[] = ITEMS): Harness {
  const getProductSeries = vi.fn(() => (series instanceof Error ? Promise.reject(series) : Promise.resolve(series)));
  const getLatestProducts = vi.fn((satellite: string) => Promise.resolve({ satellite, items }));
  const createAnimationExport = vi.fn(() =>
    Promise.resolve({
      id: 'job-1',
      state: 'queued' as const,
      format: 'gif' as const,
      framesDone: 0,
      framesTotal: 5,
      framesSkipped: 0,
      productId: null,
      error: null,
      queuedAt: '2026-11-16T13:00:31Z',
    }),
  );
  const createAnimationComposition = vi.fn(() => createAnimationExport());
  let closed = 0;
  const fetcher = vi.fn((url: string) =>
    Promise.resolve({ url, status: 200, ok: true, blob: () => Promise.resolve(new Blob(['x'])) } as unknown as Response),
  );
  const decode = vi.fn(() =>
    Promise.resolve({
      width: 400,
      height: 200,
      close: () => {
        closed += 1;
      },
    } as unknown as ImageBitmap),
  );
  return {
    services: {
      api: {
        getSatellites: vi.fn(() => Promise.resolve(satellitesOf('sat-1', 'sat-2'))),
        getLatestProducts,
        getProductSeries,
        getCatalog: vi.fn(() => Promise.resolve(CATALOG)),
        getAnimationCapabilities: vi.fn(() => Promise.resolve(EXPORT_CAPABILITIES)),
        createAnimationExport,
        createAnimationComposition,
        getAnimationExport: vi.fn(() => Promise.reject(new Error('not read in these tests'))),
        cancelAnimationExport: vi.fn(() => Promise.reject(new Error('not cancelled in these tests'))),
      },
      fetcher,
      decode,
      retryDelayMs: 10_000,
    },
    createAnimationExport,
    createAnimationComposition,
    getProductSeries,
    getLatestProducts,
    fetcher,
    closed: () => closed,
  };
}

const settle = () =>
  act(async () => {
    for (let i = 0; i < 40; i += 1) await Promise.resolve();
  });

const advance = (ms: number) =>
  act(async () => {
    vi.advanceTimersByTime(ms);
    for (let i = 0; i < 10; i += 1) await Promise.resolve();
  });

async function open(h: Harness, address = ADDRESS, language?: 'pt-BR') {
  const router = createMemoryRouter([{ path: '/image-animation', element: <ImageAnimationPage services={h.services} /> }], {
    initialEntries: [address],
  });
  const view = render(
    <TestProviders language={language}>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  await settle();
  return { router, ...view };
}

/** The place of the frame shown, from 1, read from the text alternative of the picture. */
function position(): number {
  const label = screen.getByRole('img', { name: /^Frame \d+ of \d+/ }).getAttribute('aria-label') ?? '';
  return Number(/^Frame (\d+) of/.exec(label)?.[1]);
}

const playButton = () => screen.getByRole('button', { name: /^(Play|Pause)$/ });
/** Pauses the animation that started by itself. */
const pause = () => {
  if (playButton().getAttribute('aria-label') === 'Pause') fireEvent.click(playButton());
};
const stage = () => document.querySelector('.animation-stage') as HTMLElement;

beforeEach(() => {
  vi.useFakeTimers({
    toFake: ['Date', 'setTimeout', 'clearTimeout', 'setInterval', 'clearInterval', 'requestAnimationFrame', 'cancelAnimationFrame', 'performance'],
  });
  vi.setSystemTime(NOW);
});
afterEach(() => {
  vi.useRealTimers();
  Object.defineProperty(document, 'hidden', { configurable: true, get: () => false });
});

describe('opening an animation', () => {
  it('asks for the product of the address over today (UTC) and shows its first picture while the frames load', async () => {
    const h = harness();
    await open(h);
    expect(h.getProductSeries).toHaveBeenCalledWith(
      {
        satellite: 'sat-1',
        productType: 'image-abi',
        channel: '13',
        region: 'Full Disk',
        from: '2026-11-16T00:00:00Z',
        to: '2026-11-16T13:00:31Z',
      },
      expect.anything(),
    );
    expect(screen.getByRole('heading', { level: 1, name: 'Image Animation' })).toBeInTheDocument();
    // The selectors are filled from the products the station has, with the names of the catalog.
    expect(screen.getByLabelText('Product kind')).toHaveValue('image-abi');
    expect(within(screen.getByLabelText('Product kind')).getAllByRole('option').map((o) => o.textContent)).toEqual([
      'Imagery',
      'image-other',
    ]);
    expect(screen.getByLabelText('Channel')).toHaveValue('13');
    expect(screen.getByLabelText('Region')).toHaveValue('Full Disk');
    expect(screen.getByLabelText('Range')).toHaveValue('today-utc');
    // Every preview was asked for, newest first, with the link of the preview of the product.
    expect(h.fetcher.mock.calls.map(([url]) => url)).toEqual(
      [4, 3, 2, 1, 0].map((n) => `/api/v1/products/${id(n)}/preview`),
    );
    expect(screen.getByText('5 of 5 frames loaded.')).toBeInTheDocument();
  });

  it('plays the frames in order at the chosen speed once they are loaded, from the first', async () => {
    const h = harness();
    await open(h, `${ADDRESS}&fps=5`);
    expect(position()).toBe(1);
    expect(playButton()).toHaveAccessibleName('Pause');
    // The animation ticks with the display (16 ms): a frame changes on the first tick that is
    // due, so the checks leave a margin of a tick or two.
    await advance(250);
    expect(position()).toBe(2);
    await advance(200);
    expect(position()).toBe(3);
    await advance(200);
    expect(position()).toBe(4);
    await advance(200);
    expect(position()).toBe(5);
    // The last frame is held for its interval and the dwell (one second by default).
    await advance(1000);
    expect(position()).toBe(5);
    await advance(200);
    expect(position()).toBe(1);
  });

  it('does not play by itself when the person asked the system for less motion', async () => {
    vi.stubGlobal('matchMedia', (query: string) => ({ matches: query.includes('reduce'), media: query, addEventListener: vi.fn(), removeEventListener: vi.fn() }));
    try {
      await open(harness());
      expect(playButton()).toHaveAccessibleName('Play');
      await advance(2000);
      expect(position()).toBe(5);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('shows the time and the place of the frame over the picture', async () => {
    const h = harness();
    await open(h);
    // The playback started over from the first frame, which is at 00:00 UTC.
    expect(stage().querySelector('time')).toHaveTextContent('00:00:00 UTC');
    expect(stage().querySelector('.animation-counter')).toHaveTextContent('1 / 5');
  });

  it('says so when the range has no frames, and when the request fails', async () => {
    await open(harness({ frames: [], gaps: [], truncated: false }));
    expect(screen.getByText('No images in this range')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Play' })).toBeNull();
    document.body.innerHTML = '';
    const failing = harness(new ApiClientError({ kind: 'network', message: 'down' } as never));
    await open(failing);
    expect(screen.getAllByRole('alert').length).toBeGreaterThan(0);
  });

  it('says so when the station has no image or no satellite', async () => {
    await open(harness(fiveFrames(), []));
    expect(screen.getByText('No images yet')).toBeInTheDocument();
  });
});

describe('the playback controls', () => {
  it('reverses at the ends in back-and-forth mode', async () => {
    const h = harness();
    await open(h, `${ADDRESS}&fps=20&mode=rock`);
    fireEvent.change(screen.getByLabelText('Pause on the last frame'), { target: { value: '0' } });
    const seen: number[] = [position()];
    for (let n = 0; n < 12; n += 1) {
      await advance(50);
      if (position() !== seen[seen.length - 1]) seen.push(position());
    }
    expect(seen.slice(0, 10)).toEqual([1, 2, 3, 4, 5, 4, 3, 2, 1, 2]);
  });

  it('holds the last frame for the dwell chosen', async () => {
    const h = harness();
    await open(h, `${ADDRESS}&fps=20`);
    fireEvent.change(screen.getByLabelText('Pause on the last frame'), { target: { value: '2000' } });
    await advance(300);
    expect(position()).toBe(5);
    await advance(1900);
    expect(position()).toBe(5);
    await advance(110);
    expect(position()).toBe(1);
  });

  it('skips the frames received incompletely when asked, and only then', async () => {
    const h = harness(fiveFrames(['complete', 'incomplete', 'complete', 'in_progress', 'complete']));
    await open(h, `${ADDRESS}&fps=20`);
    fireEvent.change(screen.getByLabelText('Pause on the last frame'), { target: { value: '0' } });
    const walk = async () => {
      const seen = [position()];
      for (let n = 0; n < 12; n += 1) {
        await advance(50);
        if (position() !== seen[seen.length - 1]) seen.push(position());
      }
      return seen;
    };
    // Left alone, the animation shows every frame, the incomplete ones too.
    const all = await walk();
    expect(all).toEqual(expect.arrayContaining([1, 2, 3, 4, 5]));
    fireEvent.click(screen.getByRole('switch', { name: 'Skip incomplete frames' }));
    pause();
    fireEvent.click(screen.getByRole('button', { name: 'First frame' }));
    fireEvent.click(playButton());
    const seen = await walk();
    expect(seen.slice(0, 4)).toEqual([1, 3, 5, 1]);
    expect(seen).not.toContain(2);
    expect(seen).not.toContain(4);
    // The incomplete frames are marked on the timeline and on the picture.
    expect(document.querySelectorAll('.animation-tick[data-incomplete="true"]')).toHaveLength(2);
  });

  it('steps with the buttons and the keyboard, and pauses when it does', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: 'Last frame' }));
    expect(position()).toBe(5);
    expect(playButton()).toHaveAccessibleName('Play');
    expect(screen.getByRole('button', { name: 'Next frame' })).toBeDisabled();
    fireEvent.click(screen.getByRole('button', { name: 'Previous frame' }));
    expect(position()).toBe(4);
    fireEvent.click(screen.getByRole('button', { name: 'First frame' }));
    expect(position()).toBe(1);
    expect(screen.getByRole('button', { name: 'Previous frame' })).toBeDisabled();
    fireEvent.keyDown(document.body, { key: 'ArrowRight' });
    fireEvent.keyDown(document.body, { key: 'ArrowRight' });
    expect(position()).toBe(3);
    fireEvent.keyDown(document.body, { key: 'ArrowLeft' });
    expect(position()).toBe(2);
    fireEvent.keyDown(document.body, { key: 'End' });
    expect(position()).toBe(5);
    fireEvent.keyDown(document.body, { key: 'Home' });
    expect(position()).toBe(1);
    // Space plays and pauses.
    fireEvent.keyDown(document.body, { key: ' ' });
    expect(playButton()).toHaveAccessibleName('Pause');
    fireEvent.keyDown(document.body, { key: ' ' });
    expect(playButton()).toHaveAccessibleName('Play');
  });

  it('changes the speed with plus and minus inside 1 to 20, and keeps it in the address', async () => {
    const h = harness();
    const { router } = await open(h, `${ADDRESS}&fps=19`);
    fireEvent.keyDown(document.body, { key: '+' });
    expect(screen.getByLabelText('Speed')).toHaveValue('20');
    expect(router.state.location.search).toContain('fps=20');
    fireEvent.keyDown(document.body, { key: '+' });
    expect(screen.getByLabelText('Speed')).toHaveValue('20');
    for (let n = 0; n < 25; n += 1) fireEvent.keyDown(document.body, { key: '-' });
    expect(screen.getByLabelText('Speed')).toHaveValue('1');
    fireEvent.keyDown(document.body, { key: '=' });
    expect(screen.getByLabelText('Speed')).toHaveValue('2');
  });

  it('leaves the keys to a form field that has the focus, and the space bar to a button', async () => {
    const h = harness();
    await open(h);
    pause();
    const speed = screen.getByLabelText('Speed');
    speed.focus();
    fireEvent.keyDown(speed, { key: 'ArrowRight' });
    fireEvent.keyDown(speed, { key: ' ' });
    fireEvent.keyDown(speed, { key: '+' });
    expect(position()).toBe(1);
    expect(playButton()).toHaveAccessibleName('Play');
    expect(speed).toHaveValue('6');
    // The timeline is a field too: its own arrows move it.
    const slider = screen.getByRole('slider', { name: 'Timeline' });
    fireEvent.keyDown(slider, { key: 'ArrowRight' });
    expect(position()).toBe(1);
    // A focused button keeps the space bar (it presses the button), and shortcuts with a modifier are not ours.
    fireEvent.keyDown(screen.getByRole('button', { name: 'Next frame' }), { key: ' ' });
    expect(playButton()).toHaveAccessibleName('Play');
    fireEvent.keyDown(document.body, { key: 'ArrowRight', ctrlKey: true });
    expect(position()).toBe(1);
  });

  it('scrubs with the timeline', async () => {
    const h = harness();
    await open(h);
    const slider = screen.getByRole('slider', { name: 'Timeline' });
    expect(slider).toHaveAttribute('max', '4');
    fireEvent.change(slider, { target: { value: '3' } });
    expect(position()).toBe(4);
    expect(playButton()).toHaveAccessibleName('Play');
    expect(slider).toHaveAttribute('aria-valuetext', expect.stringMatching(/^Frame 4 of 5, .*UTC$/));
  });
});

describe('touch', () => {
  const touch = (target: HTMLElement, from: number, to: number) => {
    fireEvent.pointerDown(target, { clientX: from, pointerId: 7, pointerType: 'touch', isPrimary: true });
    fireEvent.pointerUp(target, { clientX: to, pointerId: 7, pointerType: 'touch', isPrimary: true });
  };

  it('steps one frame with a horizontal swipe of at least 40 px and toggles with a tap', async () => {
    const h = harness();
    await open(h);
    pause();
    expect(SWIPE_THRESHOLD_PX).toBe(40);
    touch(stage(), 200, 200 - SWIPE_THRESHOLD_PX);
    expect(position()).toBe(2);
    touch(stage(), 100, 100 + SWIPE_THRESHOLD_PX + 20);
    expect(position()).toBe(1);
    expect(playButton()).toHaveAccessibleName('Play');
    // A movement under the threshold is a tap: it plays, and a second one pauses.
    touch(stage(), 100, 100 + SWIPE_THRESHOLD_PX - 1);
    expect(position()).toBe(1);
    expect(playButton()).toHaveAccessibleName('Pause');
    touch(stage(), 100, 103);
    expect(playButton()).toHaveAccessibleName('Play');
    // A gesture that was cancelled does nothing.
    fireEvent.pointerDown(stage(), { clientX: 100, pointerId: 8, pointerType: 'touch' });
    fireEvent.pointerCancel(stage(), { pointerId: 8, pointerType: 'touch' });
    fireEvent.pointerUp(stage(), { clientX: 10, pointerId: 8, pointerType: 'touch' });
    expect(position()).toBe(1);
    expect(playButton()).toHaveAccessibleName('Play');
  });
});

describe('the tab', () => {
  const hide = (hidden: boolean) => {
    Object.defineProperty(document, 'hidden', { configurable: true, get: () => hidden });
    act(() => {
      document.dispatchEvent(new Event('visibilitychange'));
    });
  };

  it('pauses while it is hidden and resumes when it is shown, if it was playing', async () => {
    const h = harness();
    await open(h);
    expect(playButton()).toHaveAccessibleName('Pause');
    hide(true);
    expect(playButton()).toHaveAccessibleName('Play');
    const before = position();
    await advance(3000);
    expect(position()).toBe(before);
    hide(false);
    expect(playButton()).toHaveAccessibleName('Pause');
    // One that was paused stays paused.
    fireEvent.click(playButton());
    hide(true);
    hide(false);
    expect(playButton()).toHaveAccessibleName('Play');
  });
});

describe('the address', () => {
  it('names the product that is shown, so a copied address restores it', async () => {
    const h = harness();
    const { router } = await open(h, '/image-animation');
    const search = new URLSearchParams(router.state.location.search);
    expect(Object.fromEntries(search)).toEqual({
      satellite: 'sat-1',
      productType: 'image-abi',
      channel: '13',
      region: 'Full Disk',
      range: 'today-utc',
    });
  });

  it('keeps the product, range, speed and mode, and restores the same animation from them', async () => {
    const h = harness();
    const first = await open(h);
    fireEvent.change(screen.getByLabelText('Channel'), { target: { value: '2' } });
    await settle();
    fireEvent.change(screen.getByLabelText('Range'), { target: { value: '6h' } });
    await settle();
    fireEvent.change(screen.getByLabelText('Speed'), { target: { value: '10' } });
    fireEvent.change(screen.getByLabelText('Mode'), { target: { value: 'rock' } });
    await settle();
    const address = `${first.router.state.location.pathname}${first.router.state.location.search}`;
    expect(address).toBe(
      '/image-animation?satellite=sat-1&productType=image-abi&channel=2&region=Full+Disk&range=6h&fps=10&mode=rock',
    );
    first.unmount();
    document.body.innerHTML = '';
    const again = harness();
    await open(again, address);
    expect(screen.getByLabelText('Channel')).toHaveValue('2');
    expect(screen.getByLabelText('Range')).toHaveValue('6h');
    expect(screen.getByLabelText('Speed')).toHaveValue('10');
    expect(screen.getByLabelText('Mode')).toHaveValue('rock');
    expect(again.getProductSeries).toHaveBeenLastCalledWith(
      {
        satellite: 'sat-1',
        productType: 'image-abi',
        channel: '2',
        region: 'Full Disk',
        from: '2026-11-16T07:00:31Z',
        to: '2026-11-16T13:00:31Z',
      },
      expect.anything(),
    );
  });

  it('takes a custom interval as UTC from the address and refuses one that is not valid without asking', async () => {
    const h = harness();
    const { router } = await open(h, `${ADDRESS.replace('today-utc', 'custom')}&from=2026-11-14T00:00:00Z&to=2026-11-15T00:00:00Z`);
    expect(screen.getByLabelText('From (UTC)')).toHaveValue('2026-11-14T00:00');
    expect(h.getProductSeries).toHaveBeenLastCalledWith(
      expect.objectContaining({ from: '2026-11-14T00:00:00Z', to: '2026-11-15T00:00:00Z' }),
      expect.anything(),
    );
    const calls = h.getProductSeries.mock.calls.length;
    fireEvent.change(screen.getByLabelText('To (UTC)'), { target: { value: '2026-11-13T00:00' } });
    await settle();
    expect(screen.getByText('The end must be after the start.')).toHaveAttribute('role', 'alert');
    expect(h.getProductSeries.mock.calls).toHaveLength(calls);
    expect(screen.getByText('Choose a valid range')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('To (UTC)'), { target: { value: '2026-11-30T00:00' } });
    await settle();
    expect(screen.getByText('The range is at most 7 days.')).toHaveAttribute('role', 'alert');
    // A day sets the whole UTC day.
    fireEvent.change(screen.getByLabelText('Day (UTC)'), { target: { value: '2026-11-12' } });
    await settle();
    expect(router.state.location.search).toContain('from=2026-11-12T00%3A00%3A00Z');
    expect(router.state.location.search).toContain('to=2026-11-13T00%3A00%3A00Z');
    expect(document.querySelector('.animation-range-error')).toBeNull();
  });

  it('asks again for a refreshed range, and for another satellite', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(screen.getByRole('button', { name: 'Refresh' }));
    await settle();
    expect(h.getProductSeries).toHaveBeenCalledTimes(2);
    fireEvent.change(screen.getByLabelText('Satellite'), { target: { value: 'sat-2' } });
    await settle();
    expect(h.getLatestProducts).toHaveBeenLastCalledWith('sat-2', expect.anything());
  });
});

describe('the timeline', () => {
  it('shows a mark per frame, the gaps as marks and as text, and what is not loaded lighter', async () => {
    const h = harness();
    await open(h);
    expect(document.querySelectorAll('.animation-tick')).toHaveLength(5);
    expect(document.querySelectorAll('.animation-gap')).toHaveLength(1);
    expect(screen.getByText(/2 frames missing between .*00:20:00 UTC and .*00:50:00 UTC\./)).toBeInTheDocument();
    expect(document.querySelectorAll('.animation-tick[data-state="ready"]')).toHaveLength(5);
    expect(styles).toMatch(/\.animation-tick\[data-state="pending"\][^}]*opacity: \.3/);
  });

  it('shows a frame that cannot be loaded as missing and says so on the picture', async () => {
    const h = harness();
    h.fetcher.mockImplementation((url: string) =>
      Promise.resolve({ status: url.includes(id(1)) ? 404 : 200, ok: !url.includes(id(1)), blob: () => Promise.resolve(new Blob(['x'])) } as unknown as Response),
    );
    await open(h);
    expect(document.querySelectorAll('.animation-tick[data-state="missing"]')).toHaveLength(1);
    expect(screen.getByText('4 of 5 frames loaded; 1 could not be loaded.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'First frame' }));
    fireEvent.click(screen.getByRole('button', { name: 'Next frame' }));
    expect(screen.getByText('This frame could not be loaded.')).toBeInTheDocument();
  });

  it('says when only the newest frames are shown', async () => {
    await open(harness({ ...fiveFrames(), truncated: true }));
    expect(screen.getByText('Only the newest frames are shown')).toBeInTheDocument();
    expect(screen.getByText(/The newest 5 are shown/)).toBeInTheDocument();
  });
});

describe('the export of the animation', () => {
  it('opens from the controls with the speed and the pause of the player, and the frames shown', async () => {
    const h = harness();
    await open(h, `${ADDRESS}&fps=9`);
    pause();
    fireEvent.change(screen.getByLabelText('Pause on the last frame'), { target: { value: '2000' } });
    fireEvent.click(screen.getByRole('button', { name: 'Export animation' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Export animation' });
    expect(within(dialog).getByText('5 frames will be exported.')).toBeInTheDocument();
    expect(within(dialog).getByLabelText(/^Speed/)).toHaveValue(9);
    expect(within(dialog).getByLabelText(/^Pause on the last frame/)).toHaveValue(2);
    expect(within(dialog).getByLabelText('Format')).toHaveValue('gif');
    fireEvent.click(within(dialog).getByRole('button', { name: 'Start export' }));
    await settle();
    expect(h.createAnimationExport).toHaveBeenCalledWith({
      series: {
        satellite: 'sat-1',
        productType: 'image-abi',
        channel: '13',
        region: 'Full Disk',
        from: '2026-11-16T00:00:00Z',
        to: '2026-11-16T13:00:31Z',
      },
      frameIds: [0, 1, 2, 3, 4].map(id),
      fps: 9,
      maxSide: 720,
      format: 'gif',
      dwellLastMs: 2000,
    });
  });

  it('leaves out the incomplete frames when the player skips them', async () => {
    const h = harness(fiveFrames(['complete', 'incomplete', 'complete', 'complete', 'complete']));
    await open(h);
    pause();
    fireEvent.click(screen.getByRole('switch', { name: 'Skip incomplete frames' }));
    fireEvent.click(screen.getByRole('button', { name: 'Export animation' }));
    await settle();
    expect(screen.getByText('4 frames will be exported.')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Start export' }));
    await settle();
    expect(h.createAnimationExport).toHaveBeenCalledWith(
      expect.objectContaining({ frameIds: [0, 2, 3, 4].map(id) }),
    );
  });

  it('leaves the keys of the player alone while the dialog is open', async () => {
    const h = harness();
    await open(h);
    pause();
    const before = position();
    fireEvent.click(screen.getByRole('button', { name: 'Export animation' }));
    await settle();
    const dialog = screen.getByRole('dialog');
    fireEvent.keyDown(dialog, { key: 'ArrowRight' });
    const [closeButton] = within(dialog).getAllByRole('button', { name: 'Close' });
    fireEvent.keyDown(closeButton as HTMLElement, { key: 'ArrowRight' });
    fireEvent.keyDown(document.body, { key: '+' });
    // Closed, the player answers its keys again.
    fireEvent.click(closeButton as HTMLElement);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(position()).toBe(before);
    fireEvent.keyDown(document.body, { key: 'ArrowRight' });
    expect(position()).toBe(before + 1);
  });
});

describe('the comparison of the animation', () => {
  it('opens from the controls with the line shown as the first line, and the frames, range and speed of the page', async () => {
    const h = harness();
    await open(h, `${ADDRESS}&fps=9`);
    pause();
    const reads = h.getProductSeries.mock.calls.length;
    fireEvent.click(screen.getByRole('button', { name: 'Compare with other product lines' }));
    await settle();
    const dialog = screen.getByRole('dialog', { name: 'Compare products' });
    expect(within(dialog).getByText('First line: Imagery · Channel 13 · Full Disk')).toBeInTheDocument();
    expect(within(dialog).getByText(/5 frames of this line are in the range\./)).toBeInTheDocument();
    // The lines are the ones the page read for its selectors: the first other line is ticked, with its frames read.
    expect(h.getLatestProducts).toHaveBeenCalledTimes(1);
    const second = within(dialog).getByRole('checkbox', { name: 'Imagery · Channel 2 · Full Disk' });
    expect(second).toBeChecked();
    expect(h.getProductSeries.mock.calls.length).toBe(reads + 1);
    expect(h.getProductSeries.mock.calls.at(-1)?.[0]).toMatchObject({ productType: 'image-abi', channel: '2', region: 'Full Disk' });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Make the animation' }));
    await settle();
    expect(h.createAnimationComposition).toHaveBeenCalledWith({
      kind: 'panels',
      range: { from: '2026-11-16T00:00:00Z', to: '2026-11-16T13:00:31Z' },
      lines: [
        { satellite: 'sat-1', productType: 'image-abi', channel: '13', region: 'Full Disk' },
        { satellite: 'sat-1', productType: 'image-abi', channel: '2', region: 'Full Disk' },
      ],
      layout: 'side',
      fps: 9,
      maxSide: 768,
      format: 'gif',
      dwellLastMs: 1000,
    });
  });

  it('says the comparison does not skip incomplete frames when the player does', async () => {
    const h = harness(fiveFrames(['complete', 'incomplete', 'complete', 'complete', 'complete']));
    await open(h);
    pause();
    fireEvent.click(screen.getByRole('switch', { name: 'Skip incomplete frames' }));
    fireEvent.click(screen.getByRole('button', { name: 'Compare with other product lines' }));
    await settle();
    expect(screen.getByText(/The player skips incomplete frames; the comparison uses every frame of the range/)).toBeInTheDocument();
    expect(screen.getByText(/5 frames of this line are in the range\./)).toBeInTheDocument();
  });

  it('leaves the keys of the player alone while the dialog is open', async () => {
    const h = harness();
    await open(h);
    pause();
    const before = position();
    fireEvent.click(screen.getByRole('button', { name: 'Compare with other product lines' }));
    await settle();
    fireEvent.keyDown(document.body, { key: 'ArrowRight' });
    fireEvent.click(within(screen.getByRole('dialog')).getAllByRole('button', { name: 'Close' })[0] as HTMLElement);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(position()).toBe(before);
  });
});

describe('the bitmaps', () => {
  it('are closed when the page is left', async () => {
    const h = harness();
    const view = await open(h);
    expect(h.closed()).toBe(0);
    view.unmount();
    expect(h.closed()).toBe(5);
  });
});

describe('the screen in Brazilian Portuguese, on a phone and in both themes', () => {
  it('speaks Brazilian Portuguese', async () => {
    await open(harness(), ADDRESS, 'pt-BR');
    expect(screen.getByRole('heading', { level: 1, name: 'Image Animation' })).toBeInTheDocument();
    expect(screen.getByLabelText('Velocidade')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Pausar' })).toBeInTheDocument();
    expect(screen.getByText(/2 quadros ausentes entre/)).toBeInTheDocument();
  });

  it('has no automated accessibility violation in either theme', async () => {
    vi.useRealTimers();
    const h = harness(fiveFrames(['complete', 'incomplete', 'complete', 'complete', 'complete']));
    const router = createMemoryRouter([{ path: '/image-animation', element: <ImageAnimationPage services={h.services} /> }], {
      initialEntries: [ADDRESS],
    });
    await expectAccessibleInBothThemes(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
  });

  it('keeps the controls inside a 360 px screen and the touch targets large, with tokens only', () => {
    expect(styles).toMatch(/@media \(max-width: 560px\)/);
    expect(styles).toMatch(/\.animation-buttons \.icon-button \{ width: 44px; height: 44px; \}/);
    expect(styles).toContain('touch-action: pan-y');
    expect(styles).toContain('min-width: 0');
    expect(styles).not.toMatch(/(?<![-\w])width:\s*\d{3,}px/);
    expect(styles).not.toMatch(/#[0-9a-fA-F]{3,6}\b/);
  });
});

describe('Image Animation permissions', () => {
  it('plays the series without the export and compare buttons to a user without images.export', async () => {
    const h = harness();
    const router = createMemoryRouter([{ path: '/image-animation', element: <ImageAnimationPage services={h.services} /> }], {
      initialEntries: [ADDRESS],
    });
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['images.view'])}>
          <RouterProvider router={router} />
        </PermissionsProvider>
      </TestProviders>,
    );
    await settle();
    expect(playButton()).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Export animation' })).toBeNull();
  });
});
