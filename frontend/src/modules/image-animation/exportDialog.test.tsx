// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { SocketClient } from '../../api/socket';
import {
  ANIMATION_EXPORT_CHANNEL,
  type AnimationCapabilities,
  type AnimationExportJob,
  type AnimationExportSeries,
  type SeriesFrame,
} from '../../api/types';
import { COMPOSITION_CAPABILITIES } from '../../test/animationFixtures';
import { accessibilityViolations } from '../../test/axe';
import { fakeSocketClient, TestProviders } from '../../test/providers';
import styles from '../../styles/components/animation.css?raw';
import { ExportDialog } from './ExportDialog';
import type { AnimationExportServices } from './useAnimationExport';

// Synthetic data of the shape of the animation export endpoints (the backend contract tests are
// crates/swr-api/tests/animations.rs); no real station data.
const PRODUCT = 'a'.repeat(32);

function frameId(n: number): string {
  return n.toString(16).padStart(32, '0');
}

function framesOf(count: number): SeriesFrame[] {
  return Array.from({ length: count }, (_, n) => ({
    id: frameId(n),
    time: new Date(Date.UTC(2026, 10, 16, 0, n * 10)).toISOString(),
    status: 'complete' as const,
  }));
}

const SERIES: AnimationExportSeries = {
  satellite: 'sat-1',
  productType: 'image-abi',
  channel: '13',
  region: 'Full Disk',
  from: '2026-11-16T00:00:00Z',
  to: '2026-11-16T13:00:31Z',
};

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
    framesTotal: 3,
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
  readonly services: AnimationExportServices;
  readonly capabilities: ReturnType<typeof vi.fn>;
  readonly create: ReturnType<typeof vi.fn>;
  readonly read: ReturnType<typeof vi.fn>;
  readonly cancel: ReturnType<typeof vi.fn>;
  /** Delivers a message of the `animation.export` channel. */
  readonly deliver: (message: AnimationExportJob) => void;
  readonly subscribed: () => boolean;
}

function harness(caps: AnimationCapabilities = GIF_ONLY): Harness {
  const capabilities = vi.fn(() => Promise.resolve(caps));
  const create = vi.fn(() => Promise.resolve(job()));
  const read = vi.fn(() => Promise.resolve(job()));
  const cancel = vi.fn(() => Promise.resolve({ outcome: 'cancelled' as const, job: job({ state: 'cancelled' }) }));
  let deliver: ((message: AnimationExportJob) => void) | null = null;
  let active = false;
  const socket: SocketClient = {
    ...fakeSocketClient(),
    subscribe: ((channel: string, accept: (data: unknown) => boolean, subscriber: { onEvent: (event: unknown) => void }) => {
      expect(channel).toBe(ANIMATION_EXPORT_CHANNEL);
      active = true;
      deliver = (message) => {
        // The client hands on only what the guard of the subscription accepts.
        if (accept(message)) subscriber.onEvent({ channel, seq: 1, time: '', dropped: 0, data: message });
      };
      return () => {
        active = false;
        deliver = null;
      };
    }) as SocketClient['subscribe'],
  };
  return {
    services: {
      api: {
        getAnimationCapabilities: capabilities,
        createAnimationExport: create,
        getAnimationExport: read,
        cancelAnimationExport: cancel,
      },
      socket,
      pollMs: 2000,
    },
    capabilities,
    create,
    read,
    cancel,
    deliver: (message) => {
      act(() => {
        deliver?.(message);
      });
    },
    subscribed: () => active,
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
  readonly frames?: number;
  readonly fps?: number;
  readonly dwellMs?: number;
  readonly open?: boolean;
  readonly language?: 'pt-BR';
}

function Host({ h, options = {} }: { readonly h: Harness; readonly options?: Options }) {
  return (
    <TestProviders language={options.language}>
      <MemoryRouter>
        <ExportDialog
          open={options.open ?? true}
          onClose={() => undefined}
          services={h.services}
          series={SERIES}
          frames={framesOf(options.frames ?? 3)}
          fps={options.fps ?? 8}
          dwellMs={options.dwellMs ?? 2000}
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

const start = () => screen.getByRole('button', { name: /^Start export$/ });
const field = (name: string) => screen.getByLabelText(new RegExp(`^${name}`));

beforeEach(() => {
  vi.useFakeTimers({ toFake: ['setInterval', 'clearInterval'] });
});
afterEach(() => {
  vi.useRealTimers();
  delete document.documentElement.dataset.theme;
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

  it('enables MP4 and names the encoder when the server says it can', async () => {
    const h = harness(WITH_MP4);
    await open(h);
    const format = screen.getByLabelText('Format');
    expect(within(format).getByRole('option', { name: 'MP4' })).toBeEnabled();
    expect(screen.getByText('MP4 is encoded by ffmpeg 7.1.')).toBeInTheDocument();
    fireEvent.change(format, { target: { value: 'mp4' } });
    fireEvent.click(start());
    await settle();
    expect(h.create).toHaveBeenCalledWith(expect.objectContaining({ format: 'mp4' }));
  });

  it('asks the server again each time the dialog opens', async () => {
    const h = harness(GIF_ONLY);
    const view = await open(h);
    expect(h.capabilities).toHaveBeenCalledTimes(1);
    view.rerender(<Host h={h} options={{ open: false }} />);
    await settle();
    view.rerender(<Host h={h} options={{ open: true }} />);
    await settle();
    expect(h.capabilities).toHaveBeenCalledTimes(2);
  });

  it('says so when the capabilities cannot be read', async () => {
    const h = harness();
    h.capabilities.mockRejectedValueOnce(apiError(501, 'image.index_unavailable', 'The product index is not available.'));
    await open(h);
    expect(within(screen.getByRole('dialog')).getByRole('alert')).toBeInTheDocument();
    expect(start).toThrow();
  });
});

describe('the settings', () => {
  it('start from the server defaults and the player, kept inside the limits', async () => {
    const h = harness();
    await open(h, { fps: 50, dwellMs: 2000 });
    expect(field('Size')).toHaveValue(720);
    // The speed of the player is above what the server takes: it is brought to the limit.
    expect(field('Speed')).toHaveValue(30);
    expect(field('Pause on the last frame')).toHaveValue(2);
    expect(screen.getByText('From 128 to 1,920 pixels.')).toBeInTheDocument();
    expect(screen.getByText('3 frames will be exported.')).toBeInTheDocument();
  });

  it('refuse a value outside the limits and send nothing', async () => {
    const h = harness();
    await open(h);
    fireEvent.change(field('Size'), { target: { value: '99999' } });
    expect(screen.getByText('Enter a whole number from 128 to 1,920.')).toBeInTheDocument();
    expect(field('Size')).toBeInvalid();
    fireEvent.change(field('Speed'), { target: { value: '0' } });
    fireEvent.change(field('Pause on the last frame'), { target: { value: '11' } });
    expect(screen.getByText('Enter a number of seconds from 0 to 10.')).toBeInTheDocument();
    fireEvent.click(start());
    await settle();
    expect(h.create).not.toHaveBeenCalled();
  });

  it('say the frames that will be exported, and refuse fewer than two or more than the server takes', async () => {
    const h = harness();
    const view = await open(h, { frames: 1 });
    expect(screen.getByText('1 frame will be exported.')).toBeInTheDocument();
    expect(screen.getByText(/An animation needs at least two frames and 1 is shown/)).toBeInTheDocument();
    expect(start()).toBeDisabled();
    view.unmount();
    const many = harness();
    await open(many, { frames: 301 });
    expect(screen.getByText(/at most 300 frames/)).toBeInTheDocument();
    expect(start()).toBeDisabled();
  });
});

describe('starting an export', () => {
  it('sends the series, the frames shown and the settings', async () => {
    const h = harness();
    await open(h, { fps: 8, dwellMs: 2000 });
    fireEvent.change(field('Size'), { target: { value: '1024' } });
    fireEvent.change(field('Speed'), { target: { value: '10' } });
    fireEvent.change(field('Pause on the last frame'), { target: { value: '1.5' } });
    fireEvent.click(start());
    await settle();
    expect(h.create).toHaveBeenCalledTimes(1);
    expect(h.create).toHaveBeenCalledWith({
      series: { ...SERIES },
      frameIds: [frameId(0), frameId(1), frameId(2)],
      fps: 10,
      maxSide: 1024,
      format: 'gif',
      dwellLastMs: 1500,
    });
  });

  it('shows the job that was queued, and follows it from the channel', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(start());
    await settle();
    expect(screen.getByText('Waiting for its turn')).toBeInTheDocument();
    expect(h.subscribed()).toBe(true);
    expect(screen.queryByLabelText('Size')).not.toBeInTheDocument();
    h.deliver(job({ state: 'running', framesDone: 1 }));
    expect(screen.getByText('Making the GIF animation')).toBeInTheDocument();
    const meter = screen.getByRole('meter', { name: 'Export progress' });
    expect(meter).toHaveAttribute('aria-valuenow', '33.3');
    expect(screen.getByText('1 of 3 frames')).toBeInTheDocument();
    // The message of another job, and one that goes back, change nothing.
    h.deliver(job({ id: 'job-2', state: 'running', framesDone: 3 }));
    h.deliver(job({ state: 'running', framesDone: 0 }));
    expect(screen.getByText('1 of 3 frames')).toBeInTheDocument();
    expect(screen.getByText('Making the GIF animation')).toHaveAttribute('role', 'status');
  });

  it('reads the job every two seconds while it is queued or running, and stops when it ends', async () => {
    const h = harness();
    await open(h);
    h.create.mockResolvedValueOnce(job({ state: 'running', framesDone: 0 }));
    fireEvent.click(start());
    await settle();
    expect(h.read).not.toHaveBeenCalled();
    h.read.mockResolvedValueOnce(job({ state: 'running', framesDone: 2 }));
    await advance(2000);
    expect(h.read).toHaveBeenCalledWith('job-1', expect.anything());
    expect(screen.getByText('2 of 3 frames')).toBeInTheDocument();
    h.read.mockResolvedValueOnce(job({ state: 'done', framesDone: 3, productId: PRODUCT }));
    await advance(2000);
    expect(screen.getByText('The GIF animation is ready')).toBeInTheDocument();
    const reads = h.read.mock.calls.length;
    await advance(10_000);
    expect(h.read.mock.calls).toHaveLength(reads);
    expect(h.subscribed()).toBe(false);
  });

  it('lets go of a job the server no longer knows, and says so', async () => {
    const h = harness();
    await open(h);
    fireEvent.click(start());
    await settle();
    h.read.mockRejectedValueOnce(apiError(404, 'image.export_not_found', 'There is no export job with this identifier.'));
    await advance(2000);
    expect(screen.getByText(/no longer knows this export/)).toBeInTheDocument();
    expect(start()).toBeEnabled();
  });
});

describe('the end of a job', () => {
  async function running(h: Harness) {
    const view = await open(h);
    h.create.mockResolvedValueOnce(job({ state: 'running', framesDone: 1 }));
    fireEvent.click(start());
    await settle();
    return view;
  }

  it('offers the download of the file and its place in the Image Viewer', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'done', framesDone: 3, productId: PRODUCT }));
    expect(screen.getByText('The GIF animation is ready')).toBeInTheDocument();
    const download = screen.getByRole('link', { name: 'Download the GIF file' });
    expect(download).toHaveAttribute('href', `/api/v1/products/${PRODUCT}/download`);
    expect(download).toHaveAttribute('download');
    expect(screen.getByRole('link', { name: 'Open in the Image Viewer' })).toHaveAttribute(
      'href',
      `/image-viewer?product=${PRODUCT}`,
    );
    expect(screen.queryByText(/left out of the animation/)).not.toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Cancel export' })).not.toBeInTheDocument();
  });

  it('says how many frames were left out', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'done', framesDone: 2, framesSkipped: 1, productId: PRODUCT }));
    expect(screen.getByText('1 frame could not be read and was left out of the animation.')).toBeInTheDocument();
  });

  it('shows the message of the server when the job failed', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'failed', error: { code: 'image.unknown_problem', message: 'The encoder stopped by itself.' } }));
    const alert = within(screen.getByRole('dialog')).getByRole('alert');
    expect(within(alert).getByText('The export failed')).toBeInTheDocument();
    expect(within(alert).getByText('The encoder stopped by itself.')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: /Download/ })).not.toBeInTheDocument();
  });

  it('translates a known failure and keeps the words of the server as the detail', async () => {
    const h = harness();
    await running(h);
    h.deliver(
      job({ state: 'failed', error: { code: 'image.export_too_large', message: 'the animation grew past the largest exported file' } }),
    );
    expect(screen.getByText(/grew past the largest file the station keeps/)).toBeInTheDocument();
    expect(screen.getByText('Detail: the animation grew past the largest exported file')).toBeInTheDocument();
  });

  it('says so when the job was cancelled, and starts another export on request', async () => {
    const h = harness();
    await running(h);
    h.deliver(job({ state: 'cancelled' }));
    expect(screen.getByText('The export was cancelled')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Export again' }));
    expect(start()).toBeEnabled();
    expect(field('Size')).toBeInTheDocument();
  });

  it('keeps following the job when the dialog is closed, and shows it when it is opened again', async () => {
    const h = harness();
    const view = await running(h);
    view.rerender(<Host h={h} options={{ open: false }} />);
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    h.deliver(job({ state: 'done', framesDone: 3, productId: PRODUCT }));
    view.rerender(<Host h={h} options={{ open: true }} />);
    await settle();
    expect(screen.getByRole('link', { name: 'Download the GIF file' })).toBeInTheDocument();
  });
});

describe('what the server refuses', () => {
  it('says the queue is full when it answers 429', async () => {
    const h = harness();
    await open(h);
    h.create.mockRejectedValueOnce(apiError(429, 'image.export_busy', 'An export is running and four more are waiting.'));
    fireEvent.click(start());
    await settle();
    const alert = within(screen.getByRole('dialog')).getByRole('alert');
    expect(within(alert).getByText('The export did not start')).toBeInTheDocument();
    expect(within(alert).getByText(/already exporting an animation and four more are waiting/)).toBeInTheDocument();
    expect(within(alert).getByText('Request ID: req-1')).toBeInTheDocument();
    // The settings are still there, to try again.
    expect(start()).toBeEnabled();
    expect(field('Size')).toHaveValue(720);
  });

  it('marks the setting the server names when it answers 400', async () => {
    const h = harness();
    await open(h);
    h.create.mockRejectedValueOnce(
      apiError(400, 'image.invalid_export', 'The export request is not valid.', [
        { field: 'maxSide', code: 'image.invalid_export', message: 'maxSide is too large for this many frames.' },
        { field: 'frameIds', code: 'image.invalid_export', message: 'A frame is not part of the series.' },
      ]),
    );
    fireEvent.click(start());
    await settle();
    expect(field('Size')).toBeInvalid();
    expect(screen.getByText('maxSide is too large for this many frames.')).toBeInTheDocument();
    // A setting the form has no field for is listed in the notice.
    expect(screen.getByText('frameIds: A frame is not part of the series.')).toBeInTheDocument();
    expect(screen.getByText(/The export settings are not valid/)).toBeInTheDocument();
  });

  it('says MP4 is not available when it answers 422', async () => {
    const h = harness(WITH_MP4);
    await open(h);
    h.create.mockRejectedValueOnce(apiError(422, 'image.export_unsupported', 'MP4 cannot be made: the program is gone.'));
    fireEvent.change(screen.getByLabelText('Format'), { target: { value: 'mp4' } });
    fireEvent.click(start());
    await settle();
    expect(screen.getByText(/cannot make an MP4/)).toBeInTheDocument();
  });
});

describe('cancelling', () => {
  async function running(h: Harness) {
    await open(h);
    h.create.mockResolvedValueOnce(job({ state: 'running', framesDone: 1 }));
    fireEvent.click(start());
    await settle();
  }

  it('asks the server to delete the job and shows it cancelled', async () => {
    const h = harness();
    await running(h);
    fireEvent.click(screen.getByRole('button', { name: 'Cancel export' }));
    await settle();
    expect(h.cancel).toHaveBeenCalledWith('job-1');
    expect(screen.getByText('The export was cancelled')).toBeInTheDocument();
  });

  it('waits for the job to end when the server only took the request', async () => {
    const h = harness();
    await running(h);
    h.cancel.mockResolvedValueOnce({ outcome: 'requested', job: job({ state: 'running', framesDone: 1 }) });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel export' }));
    await settle();
    expect(screen.getByText('Cancelling the export')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Cancelling' })).toBeDisabled();
    h.deliver(job({ state: 'cancelled' }));
    expect(screen.getByText('The export was cancelled')).toBeInTheDocument();
  });

  it('shows the file when the job finished before the request arrived', async () => {
    const h = harness();
    await running(h);
    h.cancel.mockResolvedValueOnce({ outcome: 'finished', job: job({ state: 'done', framesDone: 3, productId: PRODUCT }) });
    fireEvent.click(screen.getByRole('button', { name: 'Cancel export' }));
    await settle();
    expect(screen.getByRole('link', { name: 'Download the GIF file' })).toBeInTheDocument();
  });
});

describe('the dialog', () => {
  it('speaks Brazilian Portuguese', async () => {
    const h = harness();
    await open(h, { language: 'pt-BR' });
    expect(screen.getByRole('dialog', { name: 'Exportar animação' })).toBeInTheDocument();
    expect(screen.getByLabelText('Formato')).toBeInTheDocument();
    expect(screen.getByText('O MP4 não está disponível neste servidor. No encoder program is set.')).toBeInTheDocument();
    expect(screen.getByText('3 quadros serão exportados.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Iniciar exportação' })).toBeInTheDocument();
  });

  it('has no automated accessibility violation in either theme, as a form and as a running job', async () => {
    vi.useRealTimers();
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const h = harness(WITH_MP4);
      h.create.mockResolvedValue(job({ state: 'running', framesDone: 1 }));
      const view = render(<Host h={h} />);
      expect(await screen.findByLabelText('Format')).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} form`).toEqual([]);
      fireEvent.click(start());
      expect(await screen.findByRole('meter', { name: 'Export progress' })).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} running`).toEqual([]);
      act(() => {
        h.deliver(job({ state: 'done', framesDone: 3, productId: PRODUCT, framesSkipped: 1 }));
      });
      expect(await screen.findByRole('link', { name: 'Download the GIF file' })).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), `${theme} done`).toEqual([]);
      view.unmount();
    }
  });

  it('keeps the content inside a 360 px screen, with tokens only', () => {
    expect(styles).toMatch(/\.export-body \{[^}]*min-width: 0/);
    expect(styles).toMatch(/@media \(max-width: 560px\) \{\s*\.export-links \.button \{ flex: 1 1 100%/);
    expect(styles).toMatch(/\.animation-main \{[^}]*flex-wrap: wrap/);
    expect(styles).not.toMatch(/(?<![-\w])width:\s*\d{3,}px/);
    expect(styles).not.toMatch(/#[0-9a-fA-F]{3,6}\b/);
  });
});
