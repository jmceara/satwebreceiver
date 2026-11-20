// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useEffect } from 'react';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../api/errors';
import type { TilesManifest } from '../api/types';
import { TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { ImageViewer, type ImageViewerProps } from './ImageViewer';
import { useViewTransform, type ViewController } from './useViewTransform';
import { ZoomControls } from './ZoomControls';
import { TILE_CACHE_SIZE, type TileSource } from './zoomTiles';

const ID = 'cd'.repeat(16);
const ORIGINAL = { width: 4000, height: 3000 };
const PNG = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3, 4]);

const manifest: TilesManifest = {
  format: 'swr-tiles/1',
  width: 4000,
  height: 3000,
  tileSize: 512,
  levels: 4,
  encoding: 'jpeg',
  quality: 85,
  sourceChecksum: 'c'.repeat(64),
};

const fetcher = vi.fn<typeof fetch>(() =>
  Promise.resolve(new Response(PNG, { headers: { 'Content-Type': 'image/jpeg', 'Content-Length': String(PNG.byteLength) } })),
);

/** The address a `fetch` call asked for. */
const urlOf = (input: RequestInfo | URL): string => (typeof input === 'string' ? input : input instanceof URL ? input.href : input.url);

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

/** The latest controller the harness rendered, to read what the interface cannot show. */
const probe: { current: ViewController | null } = { current: null };
const drawImage = vi.fn();
const getContext = vi.fn(() => ({
  setTransform: vi.fn(),
  clearRect: vi.fn(),
  drawImage,
  imageSmoothingEnabled: true,
}));

function Harness({
  image = ORIGINAL,
  extra,
  ...props
}: Partial<ImageViewerProps> & { readonly image?: { width: number; height: number } | null; readonly extra?: React.ReactNode }) {
  const view = useViewTransform();
  const { setImage } = view;
  useEffect(() => {
    setImage(image);
  }, [image, setImage]);
  useEffect(() => {
    probe.current = view;
  });
  return (
    <ImageViewer
      src={`/api/v1/products/${ID}/preview`}
      alt="a picture"
      preview
      fetcher={fetcher}
      retryDelayMs={5}
      view={view}
      toolbar={
        <>
          <ZoomControls view={view} />
          {extra}
        </>
      }
      {...props}
    />
  );
}

/** Shows the picture on screen: its natural size is the preview's (2048 pixels wide). */
async function show(ui: React.ReactElement, natural = 2048) {
  const user = userEvent.setup();
  const rendered = render(<TestProviders>{ui}</TestProviders>);
  await settle();
  const image = screen.getByRole('img', { name: 'a picture' });
  Object.defineProperty(image, 'naturalWidth', { value: natural, configurable: true });
  Object.defineProperty(image, 'naturalHeight', { value: Math.round((natural * 3) / 4), configurable: true });
  fireEvent.load(image);
  await settle();
  return { user, image, ...rendered };
}

const percent = (): string => (document.querySelector('.viewer-zoom-level')?.textContent ?? '').replace(/\s/g, ' ');
const stage = (): HTMLElement => {
  const found = document.querySelector<HTMLElement>('.viewer-stage');
  if (found === null) throw new Error('no stage');
  return found;
};
const layer = (): HTMLElement => {
  const found = document.querySelector<HTMLElement>('.viewer-layer');
  if (found === null) throw new Error('no layer');
  return found;
};

function pointer(target: HTMLElement, type: string, x: number, y: number, id = 1, kind = 'mouse', time?: number) {
  const event = new MouseEvent(type, { clientX: x, clientY: y, button: 0, bubbles: true, cancelable: true });
  Object.defineProperty(event, 'pointerId', { value: id });
  Object.defineProperty(event, 'pointerType', { value: kind });
  if (time !== undefined) Object.defineProperty(event, 'timeStamp', { value: time });
  act(() => {
    target.dispatchEvent(event);
  });
}

beforeEach(() => {
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', { value: () => `blob:test/${String((next += 1))}`, configurable: true });
  Object.defineProperty(URL, 'revokeObjectURL', { value: () => undefined, configurable: true });
  // The area is 800 x 600 CSS pixels; the original is 4000 x 3000, so "fit" is 20 %.
  vi.spyOn(HTMLElement.prototype, 'clientWidth', 'get').mockReturnValue(800);
  vi.spyOn(HTMLElement.prototype, 'clientHeight', 'get').mockReturnValue(600);
  vi.spyOn(HTMLElement.prototype, 'getBoundingClientRect').mockReturnValue(new DOMRect(0, 0, 800, 600));
  vi.spyOn(HTMLCanvasElement.prototype, 'getContext').mockImplementation(getContext as never);
  fetcher.mockClear();
  drawImage.mockClear();
  getContext.mockClear();
  probe.current = null;
});

afterEach(() => {
  vi.restoreAllMocks();
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
});

describe('zoom with the buttons', () => {
  it('starts fitted, shows the zoom as a percentage of the original pixels and steps in and out', async () => {
    const { user } = await show(<Harness />);
    expect(percent()).toBe('20 %');
    expect(screen.getByRole('button', { name: 'Zoom out' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Fit to window' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    expect(percent()).toBe('25 %');
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    expect(percent()).toBe('100 %');
    // One original pixel for one CSS pixel: the layer is the original size, scaled by 1.
    expect(layer()).toHaveStyle({ width: '4000px', height: '3000px', transform: 'translate(0px, 0px) scale(1)' });
    await user.click(screen.getByRole('button', { name: 'Zoom out' }));
    expect(percent()).toBe('80 %');
    await user.click(screen.getByRole('button', { name: 'Fit to window' }));
    expect(percent()).toBe('20 %');
  });

  it('stops at the documented maximum and disables zoom in there', async () => {
    const { user } = await show(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    for (let n = 0; n < 12; n += 1) await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    expect(percent()).toBe('800 %');
    expect(screen.getByRole('button', { name: 'Zoom in' })).toBeDisabled();
  });

  it('announces the zoom as text and labels every control', async () => {
    await show(<Harness />);
    expect(document.querySelector('.viewer-zoom-level')).toHaveAttribute('aria-live', 'polite');
    for (const name of ['Zoom out', 'Zoom in', 'Fit to window', 'Actual size (100 %)', 'Keyboard shortcuts']) {
      expect(screen.getByRole('button', { name })).toHaveAttribute('title', name);
    }
    expect(screen.getByRole('switch', { name: 'Smooth pixels' })).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Keep the view for an image of the same size' })).toBeInTheDocument();
  });

  it('has the zoom controls disabled while the size of the original is not known', async () => {
    await show(<Harness image={null} />);
    expect(screen.getByRole('button', { name: 'Zoom in' })).toBeDisabled();
    expect(screen.getByRole('button', { name: 'Actual size (100 %)' })).toBeDisabled();
    // The picture is still shown, fitted, and not zoomable.
    expect(layer()).not.toHaveClass('viewer-layer-zoom');
  });
});

describe('zoom and pan with the mouse and touch', () => {
  it('zooms with the wheel about the pointer and moves nothing at fit', async () => {
    await show(<Harness />);
    fireEvent.wheel(stage(), { deltaY: -120, clientX: 600, clientY: 450 });
    await waitFor(() => {
      expect(Number.parseInt(percent(), 10)).toBeGreaterThan(20);
    });
    // The point under the pointer (200, 150 from the centre) stays under it.
    const view = probe.current?.view ?? null;
    expect(view).not.toBeNull();
    if (view !== null) {
      const imageX = (200 - 0) / 0.2;
      expect(200 - view.x - imageX * view.scale).toBeCloseTo(0, 3);
    }
    fireEvent.wheel(stage(), { deltaY: 600, clientX: 600, clientY: 450 });
    await waitFor(() => {
      expect(percent()).toBe('20 %');
    });
  });

  it('drags to pan, within the image', async () => {
    const { user } = await show(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    pointer(stage(), 'pointerdown', 400, 300);
    pointer(stage(), 'pointermove', 340, 270);
    await waitFor(() => {
      expect(layer()).toHaveStyle({ transform: 'translate(-60px, -30px) scale(1)' });
    });
    pointer(stage(), 'pointermove', -90000, 270);
    await waitFor(() => {
      expect(layer()).toHaveStyle({ transform: 'translate(-1600px, -30px) scale(1)' });
    });
    pointer(stage(), 'pointerup', -90000, 270);
    expect(stage()).not.toHaveAttribute('data-dragging');
  });

  it('pinches with two touches about the middle of the gesture', async () => {
    await show(<Harness />);
    pointer(stage(), 'pointerdown', 350, 300, 1, 'touch');
    pointer(stage(), 'pointerdown', 450, 300, 2, 'touch');
    pointer(stage(), 'pointermove', 250, 300, 1, 'touch');
    pointer(stage(), 'pointermove', 550, 300, 2, 'touch');
    await waitFor(() => {
      expect(Number.parseInt(percent(), 10)).toBe(60);
    });
    pointer(stage(), 'pointerup', 250, 300, 1, 'touch');
    pointer(stage(), 'pointerup', 550, 300, 2, 'touch');
  });
});

/** One touch from `from` to `to` in `ms` milliseconds, starting at time `t0`. */
function touch(from: [number, number], to: [number, number], ms: number, t0 = 1000) {
  pointer(stage(), 'pointerdown', from[0], from[1], 1, 'touch', t0);
  pointer(stage(), 'pointermove', to[0], to[1], 1, 'touch', t0 + ms / 2);
  pointer(stage(), 'pointerup', to[0], to[1], 1, 'touch', t0 + ms);
}

describe('swipe and double tap (task 225)', () => {
  const navigation = () => ({ previous: vi.fn(), next: vi.fn() });

  it('goes to the next image on a swipe to the left and to the previous on a swipe to the right, at fit', async () => {
    const nav = navigation();
    await show(<Harness navigation={nav} />);
    touch([500, 300], [380, 310], 200);
    expect(nav.next).toHaveBeenCalledTimes(1);
    expect(nav.previous).not.toHaveBeenCalled();
    touch([300, 300], [420, 290], 200, 5000);
    expect(nav.previous).toHaveBeenCalledTimes(1);
    expect(nav.next).toHaveBeenCalledTimes(1);
  });

  it('ignores a short, a slow, a vertical, a mouse and a two-finger movement', async () => {
    const nav = navigation();
    await show(<Harness navigation={nav} />);
    touch([500, 300], [470, 300], 100);
    touch([500, 300], [300, 300], 600, 3000);
    touch([400, 100], [330, 400], 200, 6000);
    pointer(stage(), 'pointerdown', 500, 300, 1, 'mouse', 9000);
    pointer(stage(), 'pointermove', 300, 300, 1, 'mouse', 9100);
    pointer(stage(), 'pointerup', 300, 300, 1, 'mouse', 9200);
    pointer(stage(), 'pointerdown', 500, 300, 1, 'touch', 12000);
    pointer(stage(), 'pointerdown', 600, 300, 2, 'touch', 12010);
    pointer(stage(), 'pointermove', 300, 300, 1, 'touch', 12100);
    pointer(stage(), 'pointerup', 300, 300, 1, 'touch', 12200);
    pointer(stage(), 'pointerup', 600, 300, 2, 'touch', 12210);
    expect(nav.next).not.toHaveBeenCalled();
    expect(nav.previous).not.toHaveBeenCalled();
  });

  it('does not swipe to another image while zoomed in: the drag pans', async () => {
    const nav = navigation();
    const { user } = await show(<Harness navigation={nav} />);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    touch([500, 300], [380, 300], 200);
    expect(nav.next).not.toHaveBeenCalled();
    expect(percent()).toBe('100 %');
  });

  it('does nothing on a swipe toward an end of the listing', async () => {
    const nav = { previous: null, next: vi.fn() };
    await show(<Harness navigation={nav} />);
    touch([300, 300], [420, 300], 200);
    expect(nav.next).not.toHaveBeenCalled();
  });

  it('toggles between fit and 100 % centered on the tap with a double tap', async () => {
    await show(<Harness />);
    expect(percent()).toBe('20 %');
    // A tap 200 px right of the centre (400, 300) in the area of 800 x 600.
    touch([600, 300], [600, 300], 50, 1000);
    touch([600, 300], [600, 300], 50, 1200);
    await waitFor(() => {
      expect(percent()).toBe('100 %');
    });
    // The tapped point (at 20 %: 200 / 0.2 = 1000 px right of the image centre) is now the centre.
    expect(probe.current?.view.x).toBeCloseTo(-1000, 3);
    touch([400, 300], [400, 300], 50, 3000);
    touch([400, 300], [400, 300], 50, 3200);
    await waitFor(() => {
      expect(percent()).toBe('20 %');
    });
  });

  it('does not take two slow or distant taps for a double tap', async () => {
    await show(<Harness />);
    touch([600, 300], [600, 300], 50, 1000);
    touch([600, 300], [600, 300], 50, 2000);
    touch([100, 100], [100, 100], 50, 2100);
    expect(percent()).toBe('20 %');
  });
});

describe('keyboard', () => {
  it('zooms, fits, goes to 100 % and pans only when zoomed, from the area', async () => {
    const { user } = await show(<Harness />);
    stage().focus();
    expect(stage()).toHaveFocus();
    // At fit the arrows do nothing.
    await user.keyboard('{ArrowRight}');
    expect(layer()).toHaveStyle({ transform: 'translate(0px, 0px) scale(0.2)' });
    await user.keyboard('+');
    expect(percent()).toBe('25 %');
    await user.keyboard('-');
    expect(percent()).toBe('20 %');
    await user.keyboard('1');
    expect(percent()).toBe('100 %');
    await user.keyboard('{ArrowRight}');
    expect(layer()).toHaveStyle({ transform: 'translate(-64px, 0px) scale(1)' });
    await user.keyboard('{ArrowDown}{ArrowDown}');
    expect(layer()).toHaveStyle({ transform: 'translate(-64px, -128px) scale(1)' });
    await user.keyboard('0');
    expect(percent()).toBe('20 %');
  });

  it('toggles the smoothing with S and draws crisp pixels from 100 % up', async () => {
    const { user, image } = await show(<Harness />);
    stage().focus();
    expect(image).not.toHaveAttribute('data-crisp');
    await user.keyboard('1');
    expect(image).toHaveAttribute('data-crisp', 'true');
    await user.keyboard('s');
    expect(screen.getByRole('switch', { name: 'Smooth pixels' })).toBeChecked();
    expect(image).not.toHaveAttribute('data-crisp');
    await user.keyboard('s');
    expect(image).toHaveAttribute('data-crisp', 'true');
  });

  it('is off while a form field has focus', async () => {
    const { user } = await show(<Harness extra={<input aria-label="a field" />} />);
    const field = screen.getByRole('textbox', { name: 'a field' });
    await user.click(field);
    await user.keyboard('+1p');
    expect(percent()).toBe('20 %');
    expect(field).toHaveValue('+1p');
  });

  it('navigates with P and N and does nothing at the ends', async () => {
    const previous = vi.fn();
    const next = vi.fn();
    const { user } = await show(<Harness navigation={{ previous, next: null }} />);
    stage().focus();
    await user.keyboard('n');
    expect(next).not.toHaveBeenCalled();
    await user.keyboard('p');
    expect(previous).toHaveBeenCalledTimes(1);
  });

  it('opens a help with the shortcuts, closes it with Escape and gives the focus back', async () => {
    const { user } = await show(<Harness />);
    const button = screen.getByRole('button', { name: 'Keyboard shortcuts' });
    await user.click(button);
    expect(button).toHaveAttribute('aria-expanded', 'true');
    const help = screen.getByRole('region', { name: 'Keyboard shortcuts' });
    expect(help).toHaveTextContent('Zoom in');
    expect(help).toHaveTextContent('Previous image');
    expect(help).toHaveTextContent('Shortcuts are off while a form field has focus.');
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('region', { name: 'Keyboard shortcuts' })).toBeNull();
    expect(button).toHaveFocus();
  });
});

describe('resolution on demand', () => {
  const tileSource = (overrides: Partial<TileSource['api']> = {}) => {
    const getTilesManifest = vi.fn(() => Promise.resolve(manifest));
    const loadTile = vi.fn(() => Promise.resolve({ width: 512, height: 512 } as unknown as CanvasImageSource));
    const source: TileSource = { id: ID, api: { getTilesManifest, ...overrides }, loadTile };
    return { source, getTilesManifest, loadTile };
  };

  it('uses the preview only while the zoom does not exceed it, then draws the visible tiles of the matching level', async () => {
    const { source, getTilesManifest, loadTile } = tileSource();
    const { user } = await show(<Harness tiles={source} />, 2048);
    // The preview is 2048 of 4000 pixels wide: up to 51 % it is enough.
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    expect(getTilesManifest).not.toHaveBeenCalled();
    expect(screen.queryByTestId('viewer-tiles')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await waitFor(() => {
      expect(getTilesManifest).toHaveBeenCalledWith(ID, expect.anything());
    });
    await waitFor(() => {
      expect(loadTile).toHaveBeenCalled();
    });
    // 100 % is the last level (3); the tiles asked for are of it and meet the area (800 x 600 of 4000 x 3000).
    const urls = loadTile.mock.calls.map((call) => (call as unknown as [string])[0]);
    expect(urls.every((url) => url.startsWith(`/api/v1/products/${ID}/tiles/3/`))).toBe(true);
    expect(urls).toContain(`/api/v1/products/${ID}/tiles/3/3/2`);
    expect(urls.length).toBeLessThanOrEqual(9);
    await waitFor(() => {
      expect(drawImage).toHaveBeenCalled();
    });
    // The preview stays drawn underneath.
    expect(screen.getByRole('img', { name: 'a picture' })).toBeInTheDocument();
    expect(screen.getByTestId('viewer-tiles')).toBeInTheDocument();
    expect(manifest.levels).toBe(4);
    expect(TILE_CACHE_SIZE).toBe(64);
  });

  it('keeps the pyramid after zooming out and in again, without asking the server again', async () => {
    const { source, getTilesManifest, loadTile } = tileSource();
    const { user } = await show(<Harness tiles={source} />, 2048);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await waitFor(() => {
      expect(loadTile).toHaveBeenCalled();
    });
    await user.click(screen.getByRole('button', { name: 'Fit to window' }));
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await settle();
    expect(getTilesManifest).toHaveBeenCalledTimes(1);
    expect(screen.getByTestId('viewer-tiles')).toBeInTheDocument();
  });

  it('asks again for a tile that failed to load', async () => {
    const getTilesManifest = vi.fn(() => Promise.resolve(manifest));
    const loadTile = vi
      .fn<(url: string) => Promise<CanvasImageSource>>()
      .mockRejectedValueOnce(new Error('aborted'))
      .mockResolvedValue({ width: 512, height: 512 } as unknown as CanvasImageSource);
    const { user } = await show(<Harness tiles={{ id: ID, api: { getTilesManifest }, loadTile }} />, 2048);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await waitFor(
      () => {
        const urls = loadTile.mock.calls.map((call) => call[0]);
        expect(urls.length).toBeGreaterThan(new Set(urls).size);
      },
      { timeout: 3000 },
    );
  });

  it('draws a coarser level at a smaller zoom', async () => {
    const { source, loadTile } = tileSource();
    const { user } = await show(<Harness tiles={source} />, 1000);
    // Natural width 1000: 30 % of the original (4000) is 1200 > 1000, tiles are wanted at level 3 - floor(log2(1/0.3)) = 2.
    for (let n = 0; n < 2; n += 1) await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    await user.click(screen.getByRole('button', { name: 'Zoom in' }));
    expect(percent()).toBe('39 %');
    await waitFor(() => {
      expect(loadTile).toHaveBeenCalled();
    });
    const urls = loadTile.mock.calls.map((call) => (call as unknown as [string])[0]);
    expect(urls.every((url) => url.includes('/tiles/2/'))).toBe(true);
  });

  it('asks again after the delay while the pyramid is not ready, keeping the preview on screen', async () => {
    const notReady = new ApiClientError({ kind: 'api', code: 'image.rendition_not_ready', message: 'm', status: 503 });
    // The second answer waits for the test: with a 5 ms delay the notice could otherwise come and go
    // before the test looks for it on a busy machine.
    let release: (value: typeof manifest) => void = () => undefined;
    const ready = new Promise<typeof manifest>((resolve) => {
      release = resolve;
    });
    const getTilesManifest = vi.fn().mockRejectedValueOnce(notReady).mockReturnValue(ready);
    const loadTile = vi.fn(() => Promise.resolve({} as CanvasImageSource));
    const { user } = await show(<Harness tiles={{ id: ID, api: { getTilesManifest }, loadTile }} />, 2048);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    expect(await screen.findByText('Full-resolution detail is being prepared. The preview is shown meanwhile.')).toBeInTheDocument();
    expect(screen.getByRole('img', { name: 'a picture' })).toBeInTheDocument();
    await waitFor(() => {
      expect(getTilesManifest).toHaveBeenCalledTimes(2);
    });
    release(manifest);
    await waitFor(() => {
      expect(loadTile).toHaveBeenCalled();
    });
    await waitFor(() => {
      expect(screen.queryByText(/is being prepared/)).toBeNull();
    });
  });

  it('uses the preview only for an image that has no tiles, and does not ask again', async () => {
    const getTilesManifest = vi.fn(() =>
      Promise.reject(new ApiClientError({ kind: 'api', code: 'image.rendition_unavailable', message: 'm', status: 422 })),
    );
    const loadTile = vi.fn();
    const { user } = await show(<Harness tiles={{ id: ID, api: { getTilesManifest }, loadTile }} />, 2048);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await waitFor(() => {
      expect(getTilesManifest).toHaveBeenCalledTimes(1);
    });
    await new Promise((resolve) => setTimeout(resolve, 40));
    await settle();
    expect(getTilesManifest).toHaveBeenCalledTimes(1);
    expect(loadTile).not.toHaveBeenCalled();
    expect(screen.queryByTestId('viewer-tiles')).toBeNull();
  });

  it('does not use a pyramid that is not the original size of the image', async () => {
    const getTilesManifest = vi.fn(() => Promise.resolve({ ...manifest, width: 1000 }));
    const loadTile = vi.fn();
    const { user } = await show(<Harness tiles={{ id: ID, api: { getTilesManifest }, loadTile }} />, 2048);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await waitFor(() => {
      expect(getTilesManifest).toHaveBeenCalled();
    });
    await settle();
    expect(loadTile).not.toHaveBeenCalled();
  });

  it('never asks for tiles when the picture shown is the full original', async () => {
    const { source, getTilesManifest } = tileSource();
    const { user } = await show(<Harness tiles={source} />, 4000);
    await user.click(screen.getByRole('button', { name: 'Actual size (100 %)' }));
    await settle();
    expect(getTilesManifest).not.toHaveBeenCalled();
  });

  it('falls back to the full image content when the product has no preview', async () => {
    const previewMissing = vi.fn<typeof fetch>((input) =>
      urlOf(input).endsWith('/preview')
        ? Promise.resolve(
            new Response(JSON.stringify({ error: { code: 'image.rendition_unavailable', class: 'x', message: 'm', requestId: 'r' } }), {
              status: 422,
              headers: { 'Content-Type': 'application/json' },
            }),
          )
        : fetcher('/content'),
    );
    render(
      <TestProviders>
        <Harness fetcher={previewMissing} fallbackSrc={`/api/v1/products/${ID}/image`} />
      </TestProviders>,
    );
    await settle();
    await settle();
    expect(previewMissing.mock.calls.map((call) => urlOf(call[0]))).toEqual([
      `/api/v1/products/${ID}/preview`,
      `/api/v1/products/${ID}/image`,
    ]);
    expect(screen.getByRole('img', { name: 'a picture' })).toBeInTheDocument();
  });
});

describe('accessibility', () => {
  it('has no automated violation with the zoom controls, in both themes', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <Harness />
      </TestProviders>,
    );
  });
});
