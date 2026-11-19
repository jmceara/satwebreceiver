// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { SocketClient } from '../../api/socket';
import {
  ANIMATION_EXPORT_CHANNEL,
  type AnimationCapabilities,
  type AnimationCompositionRequest,
  type AnimationExportJob,
  type LatestProduct,
  type SeriesFrame,
  type SeriesQuery,
} from '../../api/types';
import { COMPOSITION_CAPABILITIES } from '../../test/animationFixtures';
import { accessibilityViolations } from '../../test/axe';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import { CompareDialog, type CompareDialogProps, type CompareServices } from './CompareDialog';
import type { LineRef } from './compositionRequest';
import type { PinnedProducts } from './useCompareForm';

// Synthetic data of the shape of the animation, series and latest endpoints (the backend contract tests
// are crates/swr-api/tests/animations.rs); no real station data.
const PRODUCT = 'a'.repeat(32);
const SCAN_DAY = '2026-11-16';

function id(base: number, n: number): string {
  return (base + n).toString(16).padStart(32, '0');
}

/** Frames at the given times, `HH:MM:SS` of the day; their identifiers start at `base`. */
function framesAt(base: number, times: readonly string[]): SeriesFrame[] {
  return times.map((time, n) => ({ id: id(base, n), time: `${SCAN_DAY}T${time}Z`, status: 'complete' as const }));
}

const FIRST_BASE = 0x1000;
const FIRST_FRAMES = framesAt(FIRST_BASE, ['00:00:00', '00:10:00', '00:20:00', '00:30:00', '00:40:00']);
const FIRST: LineRef = { kind: 'image-abi', channel: '13', region: 'Full Disk' };

/** The frames of each other line, by channel. */
const SERIES: Readonly<Record<string, readonly SeriesFrame[]>> = {
  '13': FIRST_FRAMES,
  // Four of the five scans: none near 00:20.
  '2': framesAt(0x2000, ['00:00:20', '00:10:00', '00:30:50', '00:40:10']),
  // One frame, five hours away from every scan.
  '8': framesAt(0x3000, ['05:00:00']),
  // Exactly 60 seconds after the last scan, and 61 seconds after it.
  '9': framesAt(0x4000, ['00:41:00']),
  '10': framesAt(0x5000, ['00:41:01']),
};

function latest(n: number, channel: string, changes: Partial<LatestProduct> = {}): LatestProduct {
  return {
    id: id(0x9000, n),
    satellite: 'sat-1',
    productType: 'image-abi',
    channel,
    region: 'Full Disk',
    time: `${SCAN_DAY}T12:48:00.000Z`,
    status: 'complete',
    width: 400,
    height: 200,
    ...changes,
  };
}

const ITEMS = [latest(1, '13'), latest(2, '2'), latest(3, '8'), latest(4, '9'), latest(5, '10')];

const LIMITS: AnimationCapabilities['limits'] = {
  fps: { min: 1, max: 30 },
  maxSide: { min: 128, max: 1920 },
  dwellLastMs: { min: 0, max: 10_000 },
  defaultFps: 6,
  defaultMaxSide: 720,
  defaultDwellLastMs: 1000,
  maxFrames: 300,
  maxExportBytes: 200 * 1024 * 1024,
};

const GIF_ONLY: AnimationCapabilities = {
  gif: true,
  mp4: { state: 'unsupported', reason: 'No encoder program is set.', encoder: null },
  limits: LIMITS,
  composition: COMPOSITION_CAPABILITIES,
};

const WITH_MP4: AnimationCapabilities = {
  gif: true,
  mp4: { state: 'available', reason: null, encoder: 'ffmpeg 7.1' },
  limits: LIMITS,
  composition: COMPOSITION_CAPABILITIES,
};

function job(changes: Partial<AnimationExportJob> = {}): AnimationExportJob {
  return {
    id: 'job-1',
    state: 'queued',
    format: 'gif',
    framesDone: 0,
    framesTotal: 5,
    framesSkipped: 0,
    productId: null,
    error: null,
    queuedAt: '2026-11-16T13:00:00Z',
    ...changes,
  };
}

function apiError(status: number, code: string, message: string, fields: { field: string; code: string; message: string }[] = []) {
  return new ApiClientError({ kind: 'api', code, message, status, errorClass: 'x', requestId: 'req-1', fields });
}

interface Harness {
  readonly services: CompareServices;
  readonly capabilities: ReturnType<typeof vi.fn>;
  readonly create: ReturnType<typeof vi.fn<(body: AnimationCompositionRequest) => Promise<AnimationExportJob>>>;
  readonly read: ReturnType<typeof vi.fn>;
  readonly cancel: ReturnType<typeof vi.fn>;
  readonly series: ReturnType<typeof vi.fn<(query: SeriesQuery) => Promise<unknown>>>;
  readonly latestCalls: ReturnType<typeof vi.fn>;
  readonly deliver: (message: AnimationExportJob) => void;
  /** The channels whose series were asked for, in order. */
  readonly asked: () => string[];
}

function harness(caps: AnimationCapabilities = GIF_ONLY, items: readonly LatestProduct[] = ITEMS): Harness {
  const capabilities = vi.fn(() => Promise.resolve(caps));
  const create = vi.fn<(body: AnimationCompositionRequest) => Promise<AnimationExportJob>>(() => Promise.resolve(job()));
  const read = vi.fn(() => Promise.resolve(job()));
  const cancel = vi.fn(() => Promise.resolve({ outcome: 'cancelled' as const, job: job({ state: 'cancelled' }) }));
  const series = vi.fn<(query: SeriesQuery) => Promise<unknown>>((query) =>
    Promise.resolve({ frames: SERIES[query.channel ?? ''] ?? [], gaps: [], truncated: false }),
  );
  const latestCalls = vi.fn((satellite: string) => Promise.resolve({ satellite, items }));
  let deliver: ((message: AnimationExportJob) => void) | null = null;
  const socket: SocketClient = {
    ...fakeSocketClient(),
    subscribe: ((channel: string, accept: (data: unknown) => boolean, subscriber: { onEvent: (event: unknown) => void }) => {
      expect(channel).toBe(ANIMATION_EXPORT_CHANNEL);
      deliver = (message) => {
        if (accept(message)) subscriber.onEvent({ channel, seq: 1, time: '', dropped: 0, data: message });
      };
      return () => {
        deliver = null;
      };
    }) as SocketClient['subscribe'],
  };
  return {
    services: {
      api: {
        getAnimationCapabilities: capabilities,
        createAnimationComposition: create,
        getAnimationExport: read,
        cancelAnimationExport: cancel,
        getProductSeries: series as unknown as CompareServices['api']['getProductSeries'],
        getLatestProducts: latestCalls,
      },
      socket,
      pollMs: 2000,
    },
    capabilities,
    create,
    read,
    cancel,
    series,
    latestCalls,
    deliver: (message) => {
      act(() => {
        deliver?.(message);
      });
    },
    asked: () => series.mock.calls.map(([query]) => query.channel ?? ''),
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

interface Options {
  readonly open?: boolean;
  readonly language?: 'pt-BR';
  readonly props?: Partial<CompareDialogProps>;
}

function Host({ h, options = {} }: { readonly h: Harness; readonly options?: Options }) {
  return (
    <TestProviders language={options.language}>
      <MemoryRouter>
        <CompareDialog
          open={options.open ?? true}
          onClose={() => undefined}
          services={h.services}
          satellite="sat-1"
          first={FIRST}
          from={new Date(`${SCAN_DAY}T00:00:00Z`)}
          to={new Date(`${SCAN_DAY}T13:00:31Z`)}
          firstFrames={FIRST_FRAMES}
          items={ITEMS}
          catalog={null}
          fps={8}
          dwellMs={2000}
          {...options.props}
        />
      </MemoryRouter>
    </TestProviders>
  );
}

async function open(h: Harness, options: Options = {}) {
  const view = render(<Host h={h} options={options} />);
  await settle();
  return view;
}

const startAnimation = () => screen.getByRole('button', { name: 'Make the animation' });
const startSheet = () => screen.getByRole('button', { name: 'Make the contact sheet' });
const field = (name: string) => screen.getByLabelText(new RegExp(`^${name}`));
const kind = (name: RegExp | string) => screen.getByRole('radio', { name: new RegExp(typeof name === 'string' ? name : name.source) });
const lineBox = (channel: string) => screen.getByRole('checkbox', { name: new RegExp(`Channel ${channel}\\b`) });
const chooseKind = (name: RegExp | string) => {
  fireEvent.click(kind(name));
};

const RANGE = { from: '2026-11-16T00:00:00Z', to: '2026-11-16T13:00:31Z' };
const line = (channel: string, label?: string) => ({
  satellite: 'sat-1',
  productType: 'image-abi',
  channel,
  region: 'Full Disk',
  ...(label !== undefined && { label }),
});

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
});
afterEach(() => {
  vi.useRealTimers();
  delete document.documentElement.dataset.theme;
});

describe('the kinds', () => {
  it('offers the panels, the transition and the contact sheet, the panels first', async () => {
    const h = harness();
    await open(h);
    expect(screen.getByRole('dialog', { name: 'Compare products' })).toBeInTheDocument();
    const group = screen.getByRole('group', { name: 'What to make' });
    expect(within(group).getAllByRole('radio').map((radio) => radio.getAttribute('value'))).toEqual(['panels', 'transition', 'contactSheet']);
    expect(kind(/Side by side or in a grid/)).toBeChecked();
    expect(screen.getByText('First line: image-abi · Channel 13 · Full Disk')).toBeInTheDocument();
    expect(screen.getByText(/5 frames of this line are in the range\./)).toBeInTheDocument();
  });

  it('reads the capabilities each time it opens, and the product lines when the screen gives none', async () => {
    const h = harness();
    const view = await open(h, { props: { items: undefined } });
    expect(h.capabilities).toHaveBeenCalledTimes(1);
    expect(h.latestCalls).toHaveBeenCalledWith('sat-1', expect.anything());
    expect(lineBox('2')).toBeInTheDocument();
    view.rerender(<Host h={h} options={{ open: false, props: { items: undefined } }} />);
    await settle();
    view.rerender(<Host h={h} options={{ open: true, props: { items: undefined } }} />);
    await settle();
    expect(h.capabilities).toHaveBeenCalledTimes(2);
  });

  it('says so when the product lines or the capabilities cannot be read', async () => {
    const h = harness();
    h.capabilities.mockRejectedValueOnce(apiError(501, 'image.index_unavailable', 'The product index is not available.'));
    await open(h);
    expect(within(screen.getByRole('dialog')).getByRole('alert')).toBeInTheDocument();
    expect(() => startAnimation()).toThrow();
  });

  it('does not offer the animations and the contact sheets the station made as lines to compare', async () => {
    const h = harness();
    const made = [...ITEMS, latest(6, '13', { productType: 'animation' }), latest(7, '13', { productType: 'contact-sheet' })];
    await open(h, { props: { items: made } });
    expect(screen.getAllByRole('checkbox')).toHaveLength(4);
    expect(screen.queryByRole('checkbox', { name: /animation|contact-sheet/ })).not.toBeInTheDocument();
  });

  it('says there is nothing to compare with when the satellite has one line only', async () => {
    const h = harness(GIF_ONLY, [ITEMS[0] as LatestProduct]);
    await open(h, { props: { items: [ITEMS[0] as LatestProduct] } });
    expect(screen.getByText('This satellite has no other product line to compare with.')).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
  });

  it('reads the frames of the first line itself when the screen has none', async () => {
    const h = harness();
    await open(h, { props: { firstFrames: undefined } });
    const query = h.series.mock.calls.map(([asked]) => asked).find((asked) => asked.channel === '13');
    expect(query).toEqual({
      satellite: 'sat-1',
      productType: 'image-abi',
      channel: '13',
      region: 'Full Disk',
      from: '2026-11-16T00:00:00Z',
      to: '2026-11-16T13:00:31Z',
    });
    expect(screen.getByText(/5 frames of this line are in the range\./)).toBeInTheDocument();
    expect(startAnimation()).toBeEnabled();
  });
});

describe('side by side and in a grid', () => {
  it('sends the first line and the first other line in a side by side layout by default', async () => {
    const h = harness();
    await open(h);
    expect(field('Layout')).toHaveValue('side');
    expect(lineBox('2')).toBeChecked();
    fireEvent.click(startAnimation());
    await settle();
    expect(h.create).toHaveBeenCalledTimes(1);
    expect(h.create).toHaveBeenCalledWith({
      kind: 'panels',
      range: RANGE,
      lines: [line('13'), line('2')],
      layout: 'side',
      // The speed of the player, the size 768 of the contract and the pause of the player.
      fps: 8,
      maxSide: 768,
      format: 'gif',
      dwellLastMs: 2000,
    });
  });

  it('holds as many lines as the layout holds, and no more', async () => {
    const h = harness();
    await open(h);
    // Side by side holds two panels: the first line and one other.
    for (const channel of ['8', '9', '10']) expect(lineBox(channel)).toBeDisabled();
    expect(lineBox('2')).toBeEnabled();
    fireEvent.change(field('Layout'), { target: { value: 'grid2x2' } });
    expect(screen.getByText('Holds at most 4 panels, the first line included.')).toBeInTheDocument();
    fireEvent.click(lineBox('8'));
    fireEvent.click(lineBox('9'));
    expect(lineBox('10')).toBeDisabled();
    // Taking one off makes room again.
    fireEvent.click(lineBox('8'));
    expect(lineBox('10')).toBeEnabled();
    fireEvent.click(lineBox('8'));
    fireEvent.click(startAnimation());
    await settle();
    // The lines are in the order of the list, the first one first.
    expect(h.create).toHaveBeenCalledWith(
      expect.objectContaining({ kind: 'panels', layout: 'grid2x2', lines: [line('13'), line('2'), line('8'), line('9')] }),
    );
  });

  it('refuses a layout the lines do not fit, without sending anything', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(field('Layout'), { target: { value: 'grid2x2' } });
    fireEvent.click(lineBox('8'));
    fireEvent.click(lineBox('9'));
    fireEvent.change(field('Layout'), { target: { value: 'side' } });
    expect(screen.getByText('This layout takes from 1 to 1 lines besides the first and 3 are ticked.')).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
    fireEvent.click(lineBox('9'));
    fireEvent.click(lineBox('8'));
    expect(startAnimation()).toBeEnabled();
    fireEvent.click(lineBox('2'));
    expect(startAnimation()).toBeDisabled();
  });

  it('says how many scans each line matched and how many are gaps, within the tolerance', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(field('Layout'), { target: { value: 'grid3x3' } });
    fireEvent.click(lineBox('8'));
    fireEvent.click(lineBox('9'));
    await settle();
    const rows = (channel: string) => lineBox(channel).closest('li') as HTMLElement;
    expect(within(rows('2')).getByText(/4 of 5 frames matched, 1 gap\./)).toBeInTheDocument();
    expect(within(rows('8')).getByText(/0 of 5 frames matched, 5 gaps\./)).toBeInTheDocument();
    // A frame exactly 60 seconds from a scan matches it.
    expect(within(rows('9')).getByText(/1 of 5 frames matched, 4 gaps\./)).toBeInTheDocument();
    expect(within(rows('2')).getByText(/within 60 seconds of it; a panel with no frame is shown as a gap/)).toBeInTheDocument();
    fireEvent.click(lineBox('10'));
    await settle();
    // 61 seconds from the scan is no match.
    expect(within(rows('10')).getByText(/0 of 5 frames matched, 5 gaps\./)).toBeInTheDocument();
  });

  it('reads the frames of a line only when it is chosen, over the range widened by the tolerance', async () => {
    const h = harness();
    await open(h);
    expect(h.asked()).toEqual(['2']);
    const query = h.series.mock.calls[0]?.[0] as SeriesQuery;
    expect(query.from).toBe('2026-11-15T23:59:00Z');
    expect(query.to).toBe('2026-11-16T13:01:31Z');
    fireEvent.change(field('Layout'), { target: { value: 'grid2x2' } });
    fireEvent.click(lineBox('8'));
    await settle();
    expect(h.asked()).toEqual(['2', '8']);
  });

  it('shows the matched scan as a grid of previews, and a labelled tile for a gap', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(field('Layout'), { target: { value: 'grid2x2' } });
    fireEvent.click(lineBox('8'));
    await settle();
    const preview = screen.getByRole('region', { name: 'Preview' });
    expect(within(preview).getByText(/A preview made from the stored previews of one scan/)).toBeInTheDocument();
    // The first scan every line has a frame for, else the first one: the wide-angle line has none, so the first scan.
    const tiles = preview.querySelectorAll('.compare-tile');
    expect(tiles).toHaveLength(3);
    expect(tiles[0]?.querySelector('img')?.getAttribute('src')).toBe(`/api/v1/products/${id(FIRST_BASE, 0)}/preview`);
    expect(tiles[1]?.querySelector('img')?.getAttribute('src')).toBe(`/api/v1/products/${id(0x2000, 0)}/preview`);
    expect(tiles[2]?.getAttribute('data-gap')).toBe('true');
    expect(within(tiles[2] as HTMLElement).getByText('No frame within 60 seconds of this scan')).toBeInTheDocument();
    expect(within(tiles[2] as HTMLElement).getByText(/Channel 8/)).toBeInTheDocument();
    // The scan can be changed: at 00:20 the visible line has no frame either.
    fireEvent.change(field('Scan shown in the preview'), { target: { value: id(FIRST_BASE, 2) } });
    const after = screen.getByRole('region', { name: 'Preview' }).querySelectorAll('.compare-tile');
    expect(after[1]?.getAttribute('data-gap')).toBe('true');
    expect(after[1]?.querySelector('img')).toBeNull();
  });

  it('puts a label on a panel, trimmed, and refuses one longer than 64 bytes', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(field('Text on the picture: image-abi · Channel 2'), { target: { value: '  Visible ' } });
    fireEvent.change(field('Text on the picture: image-abi · Channel 13'), { target: { value: 'é'.repeat(33) } });
    expect(screen.getByText('The text is longer than 64 bytes.')).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
    fireEvent.change(field('Text on the picture: image-abi · Channel 13'), { target: { value: 'é'.repeat(32) } });
    expect(startAnimation()).toBeEnabled();
    fireEvent.click(startAnimation());
    await settle();
    expect(h.create).toHaveBeenCalledWith(
      expect.objectContaining({ lines: [line('13', 'é'.repeat(32)), line('2', 'Visible')] }),
    );
  });

  it('starts from the settings of the player, kept inside the limits, and refuses a value outside them', async () => {
    const h = harness();
    await open(h, { props: { fps: 50, dwellMs: 2000 } });
    expect(field('Size')).toHaveValue(768);
    expect(field('Speed')).toHaveValue(30);
    expect(field('Pause on the last frame')).toHaveValue(2);
    expect(screen.getByText('From 128 to 1,024 pixels.')).toBeInTheDocument();
    fireEvent.change(field('Size'), { target: { value: '2000' } });
    expect(screen.getByText('Enter a whole number from 128 to 1,024.')).toBeInTheDocument();
    expect(field('Size')).toBeInvalid();
    expect(startAnimation()).toBeDisabled();
    fireEvent.change(field('Size'), { target: { value: '512' } });
    fireEvent.change(field('Speed'), { target: { value: '12' } });
    fireEvent.change(field('Pause on the last frame'), { target: { value: '0.5' } });
    fireEvent.click(startAnimation());
    await settle();
    expect(h.create).toHaveBeenCalledWith(expect.objectContaining({ maxSide: 512, fps: 12, dwellLastMs: 500 }));
  });

  it('asks for at least two frames of the first line', async () => {
    const h = harness();
    await open(h, { props: { firstFrames: FIRST_FRAMES.slice(0, 1) } });
    expect(screen.getByText(/An animation needs at least two frames and 1 is shown/)).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
  });

  it('says that the player skips incomplete frames and the comparison does not', async () => {
    const h = harness();
    await open(h, { props: { skipsIncomplete: true } });
    expect(screen.getByText(/The player skips incomplete frames; the comparison uses every frame of the range/)).toBeInTheDocument();
  });
});

describe('the formats', () => {
  it('disables MP4 and says why when the server cannot encode it', async () => {
    const h = harness(GIF_ONLY);
    await open(h);
    const format = screen.getByLabelText('Format');
    expect(within(format).getByRole('option', { name: 'GIF' })).toBeEnabled();
    expect(within(format).getByRole('option', { name: 'MP4' })).toBeDisabled();
    expect(format).toHaveValue('gif');
    expect(screen.getByText(/MP4 is not available on this server\. No encoder program is set\./)).toBeInTheDocument();
  });

  it('sends an MP4 when the server can encode it', async () => {
    const h = harness(WITH_MP4);
    await open(h);
    expect(screen.getByText('MP4 is encoded by ffmpeg 7.1.')).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Format'), { target: { value: 'mp4' } });
    fireEvent.click(startAnimation());
    await settle();
    expect(h.create).toHaveBeenCalledWith(expect.objectContaining({ kind: 'panels', format: 'mp4' }));
  });
});

describe('the transition', () => {
  it('sends the first line and a second one with the style and the times of the server by default', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Transition/);
    expect(field('Second line')).toHaveValue(
      // The first other line.
      [ITEMS[1] as LatestProduct].map((item) => ['image-abi', item.channel, item.region].join('\u0001'))[0],
    );
    expect(field('Style')).toHaveValue('crossfade');
    expect(field('Hold each picture')).toHaveValue(0.8);
    expect(field('Duration of the change')).toHaveValue(1);
    fireEvent.click(startAnimation());
    await settle();
    expect(h.create).toHaveBeenCalledWith({
      kind: 'transition',
      range: RANGE,
      lines: [line('13'), line('2')],
      transition: { style: 'crossfade', holdMs: 800, transitionMs: 1000 },
      fps: 8,
      maxSide: 768,
      format: 'gif',
    });
  });

  it('takes the second line, the style, the times, the labels and the speed that were chosen', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Transition/);
    const second = [ITEMS[3] as LatestProduct].map((item) => ['image-abi', item.channel, item.region].join('\u0001'))[0] ?? '';
    fireEvent.change(field('Second line'), { target: { value: second } });
    fireEvent.change(field('Style'), { target: { value: 'wipe' } });
    fireEvent.change(field('Hold each picture'), { target: { value: '0.5' } });
    fireEvent.change(field('Duration of the change'), { target: { value: '1.5' } });
    fireEvent.change(field('Speed'), { target: { value: '10' } });
    fireEvent.change(field('Text on the picture: image-abi · Channel 13'), { target: { value: 'IR' } });
    await settle();
    fireEvent.click(startAnimation());
    await settle();
    expect(h.create).toHaveBeenCalledWith({
      kind: 'transition',
      range: RANGE,
      lines: [line('13', 'IR'), line('9')],
      transition: { style: 'wipe', holdMs: 500, transitionMs: 1500 },
      fps: 10,
      maxSide: 768,
      format: 'gif',
    });
  });

  it('counts the frames it will have as the server does and refuses more than the server makes', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Transition/);
    await settle();
    // Four scans have a frame of the second line: 4 * (2 * 6 + 8) frames at 8 frames/s, 0.8 s and 1 s.
    expect(screen.getByText('The animation will have 80 frames; the server makes at most 900.')).toBeInTheDocument();
    fireEvent.change(field('Speed'), { target: { value: '20' } });
    fireEvent.change(field('Hold each picture'), { target: { value: '5' } });
    fireEvent.change(field('Duration of the change'), { target: { value: '5' } });
    expect(screen.getByText(/The animation would have 1,200 frames and the server makes at most 900/)).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
    fireEvent.change(field('Hold each picture'), { target: { value: '3' } });
    expect(startAnimation()).toBeEnabled();
  });

  it('refuses times outside the limits of the server', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Transition/);
    fireEvent.change(field('Hold each picture'), { target: { value: '6' } });
    fireEvent.change(field('Duration of the change'), { target: { value: '0.05' } });
    expect(screen.getAllByText('Enter a number of seconds from 0 to 5.').length).toBeGreaterThan(0);
    expect(screen.getByText('Enter a number of seconds from 0.1 to 5.')).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
  });

  it('refuses a second line with no frame near any scan', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Transition/);
    const wide = [ITEMS[2] as LatestProduct].map((item) => ['image-abi', item.channel, item.region].join('\u0001'))[0] ?? '';
    fireEvent.change(field('Second line'), { target: { value: wide } });
    await settle();
    expect(screen.getByText(/No scan of the first line has a frame of the second line/)).toBeInTheDocument();
    expect(startAnimation()).toBeDisabled();
  });

  it('previews the change with a slider: cross-fade by opacity, wipe by the part uncovered', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Transition/);
    await settle();
    const preview = screen.getByRole('region', { name: 'Preview' });
    const images = preview.querySelectorAll<HTMLImageElement>('.compare-stack img');
    expect(images).toHaveLength(2);
    expect(images[1]?.getAttribute('src')).toBe(`/api/v1/products/${id(0x2000, 0)}/preview`);
    const slider = within(preview).getByRole('slider', { name: 'Preview of the change' });
    expect(slider).toHaveValue('50');
    expect(images[1]?.style.opacity).toBe('0.5');
    fireEvent.change(slider, { target: { value: '25' } });
    expect((preview.querySelector('.compare-over') as HTMLElement).style.opacity).toBe('0.25');
    expect(slider.getAttribute('aria-valuetext')).toContain('25 percent of the way from');
    fireEvent.change(field('Style'), { target: { value: 'wipe' } });
    const over = preview.querySelector('.compare-over') as HTMLElement;
    expect(over.style.clipPath).toMatch(/^inset\(0(px)? 75% 0(px)? 0(px)?\)$/);
    expect(over.style.opacity).toBe('');
  });
});

describe('the contact sheet', () => {
  async function sheet(h: Harness, options: Options = {}) {
    const view = await open(h, options);
    chooseKind(/Contact sheet/);
    await settle();
    return view;
  }

  it('starts from the newest scan and lists what each other line has for it', async () => {
    const h = harness();
    await sheet(h);
    const scan = field('Scan') as HTMLSelectElement;
    // The scans are listed newest first, and the newest is the one chosen.
    expect(scan).toHaveValue(id(FIRST_BASE, 4));
    expect([...scan.options].map((option) => option.value)).toEqual([4, 3, 2, 1, 0].map((n) => id(FIRST_BASE, n)));
    // Every line is read, to say what it has for the scan.
    expect(h.asked().sort()).toEqual(['10', '2', '8', '9']);
    expect(within(lineBox('2').closest('li') as HTMLElement).getByText(/Frame of .*, 10 s from the scan\./)).toBeInTheDocument();
    // Exactly 60 seconds away is a rendition; 61 seconds away is none, and cannot be added.
    expect(within(lineBox('9').closest('li') as HTMLElement).getByText(/Frame of .*, 60 s from the scan\./)).toBeInTheDocument();
    expect(lineBox('9')).toBeEnabled();
    expect(lineBox('10')).toBeDisabled();
    expect(within(lineBox('10').closest('li') as HTMLElement).getByText('No rendition for this scan: no frame within 60 seconds.')).toBeInTheDocument();
    expect(lineBox('8')).toBeDisabled();
    expect(lineBox('2')).toBeEnabled();
  });

  it('sends the products of the scan in the order of the list, with the labels that were written', async () => {
    const h = harness();
    await sheet(h);
    fireEvent.click(lineBox('9'));
    fireEvent.change(field('Text on the picture: image-abi · Channel 2'), { target: { value: 'Visible' } });
    fireEvent.click(startSheet());
    await settle();
    expect(h.create).toHaveBeenCalledTimes(1);
    expect(h.create).toHaveBeenCalledWith({
      kind: 'contactSheet',
      productIds: [id(FIRST_BASE, 4), id(0x2000, 3), id(0x4000, 0)],
      labels: [null, 'Visible', null],
      maxSide: 768,
      format: 'png',
    });
  });

  it('follows the scan that is chosen: a line with no frame near it cannot be added, and fewer than two pictures cannot start', async () => {
    const h = harness();
    await sheet(h);
    // The default selection holds the visible line: it has a frame within 60 seconds of 00:40 only.
    fireEvent.change(field('Scan'), { target: { value: id(FIRST_BASE, 3) } });
    await settle();
    expect(within(lineBox('2').closest('li') as HTMLElement).getByText(/Frame of .*, 50 s from the scan\./)).toBeInTheDocument();
    expect(startSheet()).toBeEnabled();
    fireEvent.change(field('Scan'), { target: { value: id(FIRST_BASE, 2) } });
    await settle();
    // Nearest frame of the visible line is ten minutes away: no rendition, so it is off the sheet.
    expect(lineBox('2')).toBeDisabled();
    expect(lineBox('2')).not.toBeChecked();
    expect(within(lineBox('2').closest('li') as HTMLElement).getByText(/No rendition for this scan/)).toBeInTheDocument();
    expect(screen.getByText('A contact sheet needs at least two pictures. Tick another rendition.')).toBeInTheDocument();
    expect(startSheet()).toBeDisabled();
  });

  it('sends a JPEG when it is asked for, and a size inside the limits of the composition', async () => {
    const h = harness();
    await sheet(h);
    fireEvent.change(screen.getByLabelText('Format'), { target: { value: 'jpeg' } });
    expect(within(screen.getByLabelText('Format')).getAllByRole('option').map((option) => option.textContent)).toEqual(['PNG', 'JPEG']);
    fireEvent.change(field('Size'), { target: { value: '640' } });
    fireEvent.click(startSheet());
    await settle();
    expect(h.create).toHaveBeenCalledWith({ kind: 'contactSheet', productIds: [id(FIRST_BASE, 4), id(0x2000, 3)], maxSide: 640, format: 'jpeg' });
  });

  it('has no speed, no pause and no choice of GIF or MP4: a sheet is a still picture', async () => {
    const h = harness();
    await sheet(h);
    expect(screen.queryByLabelText(/^Speed/)).not.toBeInTheDocument();
    expect(screen.queryByLabelText(/^Pause on the last frame/)).not.toBeInTheDocument();
    expect(within(screen.getByLabelText('Format')).queryByRole('option', { name: 'GIF' })).not.toBeInTheDocument();
  });

  it('shows the sheet as a labelled grid of the previews of the renditions', async () => {
    const h = harness();
    await sheet(h);
    fireEvent.click(lineBox('9'));
    fireEvent.change(field('Text on the picture: image-abi · Channel 9'), { target: { value: 'Window' } });
    const tiles = screen.getByRole('region', { name: 'Preview' }).querySelectorAll('.compare-tile');
    expect([...tiles].map((tile) => tile.querySelector('img')?.getAttribute('src'))).toEqual([
      `/api/v1/products/${id(FIRST_BASE, 4)}/preview`,
      `/api/v1/products/${id(0x2000, 3)}/preview`,
      `/api/v1/products/${id(0x4000, 0)}/preview`,
    ]);
    expect(within(tiles[2] as HTMLElement).getByText('Window')).toBeInTheDocument();
    expect(within(tiles[1] as HTMLElement).getByText('image-abi · Channel 2 · Full Disk')).toBeInTheDocument();
  });

  it('holds at most nine pictures', async () => {
    const many = [latest(1, '13'), ...Array.from({ length: 10 }, (_, n) => latest(2 + n, String(20 + n)))];
    const h = harness(GIF_ONLY, many);
    h.series.mockImplementation((query) =>
      Promise.resolve({
        frames: query.channel === '13' ? FIRST_FRAMES : framesAt(0x6000 + Number(query.channel) * 16, ['00:40:00']),
        gaps: [],
        truncated: false,
      }),
    );
    await open(h, { props: { items: many } });
    chooseKind(/Contact sheet/);
    await settle();
    // The first other line is ticked already: seven more make eight.
    for (let n = 1; n < 8; n += 1) fireEvent.click(lineBox(String(20 + n)));
    // The first picture and eight others are nine: the tenth is off.
    expect(lineBox('28')).toBeDisabled();
    expect(lineBox('29')).toBeDisabled();
    fireEvent.click(startSheet());
    await settle();
    const body = h.create.mock.calls[0]?.[0];
    expect(body?.kind === 'contactSheet' && body.productIds).toHaveLength(9);
  });
});

describe('the images the screen chose', () => {
  const PINNED: PinnedProducts = {
    scan: { id: id(FIRST_BASE, 3), time: `${SCAN_DAY}T00:30:00Z`, status: 'complete' },
    other: { line: { kind: 'image-abi', channel: '2', region: 'Full Disk' }, id: id(0x2000, 2), time: `${SCAN_DAY}T00:30:50Z` },
  };
  const SECOND: LineRef = PINNED.other.line;

  it('starts from the second line it was given, and makes the contact sheet of the two images themselves', async () => {
    const h = harness();
    await open(h, { props: { pinned: PINNED, second: SECOND } });
    expect(lineBox('2')).toBeChecked();
    chooseKind(/Contact sheet/);
    await settle();
    expect(field('Scan')).toHaveValue(PINNED.scan.id);
    fireEvent.click(startSheet());
    await settle();
    expect(h.create).toHaveBeenCalledWith({
      kind: 'contactSheet',
      productIds: [PINNED.scan.id, PINNED.other.id],
      maxSide: 768,
      format: 'png',
    });
  });

  it('adds the scan of the first image to the scans when the range returns too many to hold it', async () => {
    const h = harness();
    await open(h, { props: { pinned: PINNED, second: SECOND, firstFrames: FIRST_FRAMES.filter((frame) => frame.id !== PINNED.scan.id) } });
    chooseKind(/Contact sheet/);
    await settle();
    expect(field('Scan')).toHaveValue(PINNED.scan.id);
    expect(within(field('Scan')).getAllByRole('option')).toHaveLength(5);
  });

  it('does not offer the contact sheet when the two images are not within the tolerance, and says why', async () => {
    const h = harness();
    const far: PinnedProducts = { ...PINNED, other: { ...PINNED.other, time: `${SCAN_DAY}T00:31:01Z` } };
    await open(h, { props: { pinned: far, second: SECOND } });
    expect(kind(/Contact sheet/)).toBeDisabled();
    expect(kind(/Contact sheet/)).toHaveAccessibleDescription(/more than 60 seconds apart/);
    expect(kind(/Side by side or in a grid/)).toBeEnabled();
    expect(kind(/Transition/)).toBeEnabled();
    // Exactly the tolerance is still one scan.
    const edge: PinnedProducts = { ...PINNED, other: { ...PINNED.other, time: `${SCAN_DAY}T00:31:00Z` } };
    const again = harness();
    await open(again, { props: { pinned: edge, second: SECOND } });
    expect(screen.getAllByRole('radio', { name: /Contact sheet/ }).some((radio) => !(radio as HTMLInputElement).disabled)).toBe(true);
  });
});

describe('the job', () => {
  async function running(h: Harness, format: AnimationExportJob['format'] = 'gif') {
    await open(h);
    h.create.mockResolvedValueOnce(job({ state: 'running', framesDone: 1, format }));
    fireEvent.click(startAnimation());
    await settle();
  }

  it('shows the job that was queued and follows it from the channel, with its progress', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(startAnimation());
    await settle();
    expect(screen.getByText('Waiting for its turn')).toBeInTheDocument();
    expect(screen.queryByLabelText('Layout')).not.toBeInTheDocument();
    h.deliver(job({ state: 'running', framesDone: 1 }));
    const state = screen.getByText('Making the GIF file');
    expect(state).toHaveAttribute('role', 'status');
    expect(screen.getByRole('meter', { name: 'Progress' })).toHaveAttribute('aria-valuenow', '20');
    expect(screen.getByText('1 of 5 steps')).toBeInTheDocument();
    // The message of another job, and one that goes back, change nothing.
    h.deliver(job({ id: 'job-2', state: 'running', framesDone: 5 }));
    h.deliver(job({ state: 'running', framesDone: 0 }));
    expect(screen.getByText('1 of 5 steps')).toBeInTheDocument();
  });

  it('reads the job every two seconds as a fallback, and stops when it ends', async () => {
    const h = harness();
    await open(h);
    h.create.mockResolvedValueOnce(job({ state: 'running' }));
    fireEvent.click(startAnimation());
    await settle();
    h.read.mockResolvedValueOnce(job({ state: 'running', framesDone: 3 }));
    await advance(2000);
    expect(h.read).toHaveBeenCalledWith('job-1', expect.anything());
    expect(screen.getByText('3 of 5 steps')).toBeInTheDocument();
    h.read.mockResolvedValueOnce(job({ state: 'done', framesDone: 5, productId: PRODUCT }));
    await advance(2000);
    expect(screen.getByText('The GIF file is ready')).toBeInTheDocument();
    const reads = h.read.mock.calls.length;
    await advance(10_000);
    expect(h.read.mock.calls).toHaveLength(reads);
  });

  it('offers the download and the Image Viewer when an animation is done', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'done', framesDone: 5, productId: PRODUCT, framesSkipped: 1 }));
    expect(screen.getByRole('link', { name: 'Download the GIF file' })).toHaveAttribute('href', `/api/v1/products/${PRODUCT}/download`);
    expect(screen.getByRole('link', { name: 'Open in the Image Viewer' })).toHaveAttribute('href', `/image-viewer?product=${PRODUCT}`);
    expect(screen.getByText('1 frame could not be read and was left out of the animation.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel export' })).not.toBeInTheDocument();
  });

  it('names a contact sheet by its format, and opens a PNG in the viewer but not a JPEG', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Contact sheet/);
    await settle();
    h.create.mockResolvedValueOnce(job({ state: 'running', format: 'png' }));
    fireEvent.click(startSheet());
    await settle();
    expect(screen.getByText('Making the PNG file')).toBeInTheDocument();
    h.deliver(job({ state: 'done', format: 'png', framesDone: 2, framesTotal: 2, productId: PRODUCT }));
    expect(screen.getByRole('link', { name: 'Download the PNG file' })).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Open in the Image Viewer' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Export again' }));
    chooseKind(/Contact sheet/);
    h.create.mockResolvedValueOnce(job({ id: 'job-2', state: 'running', format: 'jpeg' }));
    fireEvent.click(startSheet());
    await settle();
    h.deliver(job({ id: 'job-2', state: 'done', format: 'jpeg', framesDone: 2, framesTotal: 2, productId: PRODUCT }));
    expect(screen.getByRole('link', { name: 'Download the JPEG file' })).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Open in the Image Viewer' })).not.toBeInTheDocument();
  });

  it('keeps the choices when another comparison is made after a job ended', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'done', framesDone: 5, productId: PRODUCT }));
    fireEvent.click(screen.getByRole('button', { name: 'Export again' }));
    expect(field('Size')).toHaveValue(768);
    expect(lineBox('2')).toBeChecked();
  });

  it('shows the words of the server and a translated sentence when the job failed', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'failed', error: { code: 'image.export_too_large', message: 'the animation grew past the largest exported file' } }));
    const alert = within(screen.getByRole('dialog')).getByRole('alert');
    expect(within(alert).getByText('The picture could not be made')).toBeInTheDocument();
    expect(within(alert).getByText(/grew past the largest file the station keeps/)).toBeInTheDocument();
    expect(within(alert).getByText('Detail: the animation grew past the largest exported file')).toBeInTheDocument();
  });

  it('says so when the job was cancelled', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'cancelled' }));
    expect(screen.getByText('The job was cancelled')).toBeInTheDocument();
  });

  it('asks the server to delete the job when it is cancelled, and waits when the server only took the request', async () => {
    const h = harness();
    await running(h);
    h.cancel.mockResolvedValueOnce({ outcome: 'requested', job: job({ state: 'running', framesDone: 1 }) });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel export' }));
    await settle();
    expect(h.cancel).toHaveBeenCalledWith('job-1');
    expect(screen.getByText('Cancelling the job')).toBeInTheDocument();
    h.deliver(job({ state: 'cancelled' }));
    expect(screen.getByText('The job was cancelled')).toBeInTheDocument();
  });

  it('keeps following the job when the dialog is closed, and shows it when it is opened again', async () => {
    const h = harness();
    const view = await open(h);
    h.create.mockResolvedValueOnce(job({ state: 'running' }));
    fireEvent.click(startAnimation());
    await settle();
    view.rerender(<Host h={h} options={{ open: false }} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    h.deliver(job({ state: 'done', framesDone: 5, productId: PRODUCT }));
    view.rerender(<Host h={h} options={{ open: true }} />);
    await settle();
    expect(screen.getByRole('link', { name: 'Download the GIF file' })).toBeInTheDocument();
  });
});

describe('what the server refuses', () => {
  it('says the queue is full when it answers 429, and keeps the choices to try again', async () => {
    const h = harness();
    await open(h);
    h.create.mockRejectedValueOnce(apiError(429, 'image.export_busy', 'An export is running and four more are waiting.'));
    fireEvent.click(startAnimation());
    await settle();
    const alert = within(screen.getByRole('dialog')).getByRole('alert');
    expect(within(alert).getByText('The comparison did not start')).toBeInTheDocument();
    expect(within(alert).getByText(/already exporting an animation and four more are waiting/)).toBeInTheDocument();
    expect(within(alert).getByText('Request ID: req-1')).toBeInTheDocument();
    expect(startAnimation()).toBeEnabled();
    expect(field('Size')).toHaveValue(768);
  });

  it('says MP4 is not available when it answers 422', async () => {
    const h = harness(WITH_MP4);
    await open(h);
    h.create.mockRejectedValueOnce(apiError(422, 'image.export_unsupported', 'MP4 cannot be made: the program is gone.'));
    fireEvent.change(screen.getByLabelText('Format'), { target: { value: 'mp4' } });
    fireEvent.click(startAnimation());
    await settle();
    expect(screen.getByText(/cannot make an MP4/)).toBeInTheDocument();
  });

  it('marks the member the server names when it answers 400, next to its control', async () => {
    const h = harness();
    await open(h);
    h.create.mockRejectedValueOnce(
      apiError(400, 'image.invalid_export', 'The export request is not valid.', [
        { field: 'layout', code: 'image.invalid_export', message: 'The layout is side, grid2x2 or grid3x3.' },
        { field: 'maxSide', code: 'image.invalid_export', message: 'maxSide is too small for this many panels.' },
        { field: 'lines[1]', code: 'image.invalid_export', message: 'The line has no frame in the range.' },
        { field: 'frames', code: 'image.invalid_export', message: 'The first line needs at least two frames.' },
      ]),
    );
    fireEvent.click(startAnimation());
    await settle();
    expect(field('Layout')).toBeInvalid();
    expect(screen.getByText('The layout is side, grid2x2 or grid3x3.')).toBeInTheDocument();
    expect(field('Size')).toBeInvalid();
    expect(screen.getByText('maxSide is too small for this many panels.')).toBeInTheDocument();
    // The lines have a place of their own in the form; a member with none is listed in the notice and in the form.
    expect(screen.getByText('The line has no frame in the range.')).toBeInTheDocument();
    expect(screen.getByText('frames: The first line needs at least two frames.')).toBeInTheDocument();
    expect(screen.getByText(/The export settings are not valid/)).toBeInTheDocument();
  });

  it('marks the pictures of a contact sheet when the server refuses them', async () => {
    const h = harness();
    await open(h);
    chooseKind(/Contact sheet/);
    await settle();
    h.create.mockRejectedValueOnce(
      apiError(400, 'image.invalid_export', 'The export request is not valid.', [
        { field: 'productIds', code: 'image.invalid_export', message: 'The products are not renditions of one scan.' },
      ]),
    );
    fireEvent.click(startSheet());
    await settle();
    expect(screen.getByText('The products are not renditions of one scan.')).toBeInTheDocument();
  });
});

describe('the dialog', () => {
  it('speaks Brazilian Portuguese', async () => {
    const h = harness();
    await open(h, { language: 'pt-BR' });
    expect(screen.getByRole('dialog', { name: 'Comparar produtos' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'O que gerar' })).toBeInTheDocument();
    expect(screen.getByText(/4 de 5 quadros combinados, 1 lacuna\./)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Gerar a animação' })).toBeInTheDocument();
    expect(screen.getByRole('region', { name: 'Prévia' })).toBeInTheDocument();
  });

  it('has no automated accessibility violation in either theme, in every kind and while a job runs', async () => {
    vi.useRealTimers();
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const h = harness(WITH_MP4);
      h.create.mockResolvedValue(job({ state: 'running', framesDone: 1 }));
      const view = render(<Host h={h} />);
      expect(await screen.findByLabelText('Layout')).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} panels`).toEqual([]);
      chooseKind(/Transition/);
      expect(await screen.findByLabelText('Style')).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} transition`).toEqual([]);
      chooseKind(/Contact sheet/);
      expect(await screen.findByLabelText('Scan')).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} sheet`).toEqual([]);
      chooseKind(/Side by side or in a grid/);
      fireEvent.click(startAnimation());
      expect(await screen.findByRole('meter', { name: 'Progress' })).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} running`).toEqual([]);
      view.unmount();
    }
  });
});
