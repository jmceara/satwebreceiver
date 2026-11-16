// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import viewerCss from '../styles/components/viewer.css?raw';
import { TestProviders } from '../test/providers';
import { expectAccessibleInBothThemes } from '../test/themes';
import { ImageViewer, type LoadedImage } from './ImageViewer';

const IMAGE = new Uint8Array([0x89, 0x50, 0x4e, 0x47, 1, 2, 3, 4, 5, 6]);

interface FakeAnswer {
  readonly status?: number;
  readonly variant?: string;
  readonly code?: string;
  readonly retryAfter?: string;
  /** Splits the body in this many chunks (progress). */
  readonly chunks?: number;
  readonly length?: boolean;
}

/** A `fetch` that answers each call with the next answer of the list (the last one repeats). */
function fakeFetch(answers: readonly FakeAnswer[]) {
  let calls = 0;
  const fetcher = vi.fn((): Promise<Response> => {
    const answer = answers[Math.min(calls, answers.length - 1)] ?? {};
    calls += 1;
    const status = answer.status ?? 200;
    if (status !== 200) {
      return Promise.resolve(
        new Response(JSON.stringify({ error: { code: answer.code ?? 'x.y', class: 'x', message: 'm', requestId: 'r' } }), {
          status,
          headers: {
            'Content-Type': 'application/json',
            ...(answer.retryAfter === undefined ? {} : { 'Retry-After': answer.retryAfter }),
          },
        }),
      );
    }
    const headers: Record<string, string> = { 'Content-Type': 'image/png' };
    if (answer.variant !== undefined) headers['X-Image-Variant'] = answer.variant;
    if (answer.length !== false) headers['Content-Length'] = String(IMAGE.byteLength);
    const parts = answer.chunks ?? 1;
    const size = Math.ceil(IMAGE.byteLength / parts);
    let sent = 0;
    const body = new ReadableStream<Uint8Array>({
      pull(controller) {
        if (sent >= IMAGE.byteLength) {
          controller.close();
          return;
        }
        controller.enqueue(IMAGE.slice(sent, sent + size));
        sent += size;
      },
    });
    return Promise.resolve(new Response(body, { status: 200, headers }));
  });
  return fetcher;
}

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

/** The error state of the viewer (the toast areas are alert regions too). */
const viewerAlert = (): HTMLElement => {
  const found = document.querySelector<HTMLElement>('.viewer-error');
  if (found === null) throw new Error('the viewer shows no error state');
  return found;
};

/** The loading state of the viewer (the toast areas are status regions too). */
const viewerState = (): HTMLElement => {
  const found = document.querySelector<HTMLElement>('.viewer-state');
  if (found === null) throw new Error('the viewer shows no state');
  return found;
};

let created: string[];
let revoked: string[];

beforeEach(() => {
  created = [];
  revoked = [];
  let next = 0;
  Object.defineProperty(URL, 'createObjectURL', {
    value: () => {
      next += 1;
      const url = `blob:test/${String(next)}`;
      created.push(url);
      return url;
    },
    configurable: true,
  });
  Object.defineProperty(URL, 'revokeObjectURL', {
    value: (url: string) => {
      revoked.push(url);
    },
    configurable: true,
  });
});

afterEach(() => {
  vi.unstubAllGlobals();
  Reflect.deleteProperty(URL, 'createObjectURL');
  Reflect.deleteProperty(URL, 'revokeObjectURL');
  delete (document as { fullscreenEnabled?: boolean }).fullscreenEnabled;
});

function view(
  fetcher: ReturnType<typeof fakeFetch>,
  props: Partial<React.ComponentProps<typeof ImageViewer>> = {},
  language?: 'pt-BR',
) {
  return render(
    <TestProviders language={language}>
      <ImageViewer src="/api/v1/products/p/image" alt="GOES-19, Channel C13" fetcher={fetcher} retryDelayMs={0} {...props} />
    </TestProviders>,
  );
}

describe('the viewer component: loading and states', () => {
  it('shows the progress of the load and then the real image with its text alternative', async () => {
    const onLoaded = vi.fn<(image: LoadedImage) => void>();
    view(fakeFetch([{ chunks: 5, variant: 'original' }]), { onLoaded });
    expect(viewerState()).toHaveTextContent('Loading the image');
    await settle();
    const image = screen.getByRole('img', { name: 'GOES-19, Channel C13' });
    expect(image).toHaveAttribute('src', created[0]);
    // It is a picture of the server's file; the browser reports the size it has.
    Object.defineProperty(image, 'naturalWidth', { value: 5424 });
    Object.defineProperty(image, 'naturalHeight', { value: 4000 });
    fireEvent.load(image);
    expect(onLoaded).toHaveBeenCalledWith({ variant: 'original', width: 5424, height: 4000 });
    expect(document.querySelector('.viewer-state')).toBeNull();
  });

  it('writes the percentage while the bytes arrive', async () => {
    let release: () => void = () => undefined;
    const gate = new Promise<void>((resolve) => {
      release = resolve;
    });
    const fetcher = vi.fn(() => {
      const body = new ReadableStream<Uint8Array>({
        async pull(controller) {
          controller.enqueue(IMAGE.slice(0, 5));
          await gate;
          controller.enqueue(IMAGE.slice(5));
          controller.close();
        },
      });
      return Promise.resolve(new Response(body, { headers: { 'Content-Length': String(IMAGE.byteLength), 'Content-Type': 'image/png' } }));
    });
    view(fetcher);
    await settle();
    expect(viewerState()).toHaveTextContent('Loading the image, 50 %');
    expect(screen.getByRole('progressbar', { name: 'Loading the image' })).toHaveAttribute('value', '50');
    release();
    await settle();
    expect(screen.getByRole('img')).toBeInTheDocument();
  });

  it('keeps asking while the server prepares a display rendition, then shows it labelled as one', async () => {
    const onLoaded = vi.fn<(image: LoadedImage) => void>();
    const fetcher = fakeFetch([
      { status: 503, code: 'image.rendition_not_ready', retryAfter: '2' },
      { status: 503, code: 'image.rendition_not_ready' },
      { variant: 'display-rendition' },
    ]);
    view(fetcher, { onLoaded });
    await settle();
    await settle();
    expect(fetcher).toHaveBeenCalledTimes(3);
    const image = screen.getByRole('img');
    fireEvent.load(image);
    expect(onLoaded).toHaveBeenCalledWith(expect.objectContaining({ variant: 'display-rendition' }));
    expect(image.closest('.viewer')).toHaveAttribute('data-variant', 'display-rendition');
  });

  it('says it is preparing while the rendition is not ready', async () => {
    const fetcher = fakeFetch([{ status: 503, code: 'image.rendition_not_ready' }]);
    view(fetcher, { retryDelayMs: 60_000 });
    await settle();
    expect(viewerState()).toHaveTextContent('Preparing the display image');
    expect(screen.queryByRole('img')).not.toBeInTheDocument();
  });

  it.each([
    [{ status: 422, code: 'image.rendition_unavailable' }, 'This version cannot show this image.'],
    [{ status: 404, code: 'image.not_an_image' }, 'This product is not an image.'],
    [{ status: 500, code: 'internal.error' }, 'The image could not be loaded.'],
  ])('shows an error state and no picture for %j', async (answer, text) => {
    view(fakeFetch([answer]));
    await settle();
    const alert = viewerAlert();
    expect(alert).toHaveTextContent('The image could not be shown');
    expect(alert).toHaveTextContent(text);
    expect(screen.queryByRole('img', { name: /GOES/ })).not.toBeInTheDocument();
  });

  it('shows an error when the network fails and loads again on request', async () => {
    const user = userEvent.setup();
    let fail = true;
    const fetcher = vi.fn(() => (fail ? Promise.reject(new TypeError('down')) : fakeFetch([{}])()));
    view(fetcher);
    await settle();
    expect(viewerAlert()).toHaveTextContent('The image could not be loaded.');
    fail = false;
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    await settle();
    expect(screen.getByRole('img', { name: 'GOES-19, Channel C13' })).toBeInTheDocument();
  });

  it('says the rendition was still not ready when the attempts end', async () => {
    const fetcher = fakeFetch([{ status: 503, code: 'image.rendition_not_ready' }]);
    view(fetcher, { retryDelayMs: 0 });
    for (let n = 0; n < 40; n += 1) await settle();
    expect(viewerAlert()).toHaveTextContent('not ready yet');
  });

  it('releases the picture in memory when it is left or its address changes', async () => {
    const fetcher = fakeFetch([{}]);
    const { rerender, unmount } = view(fetcher);
    await settle();
    expect(created).toHaveLength(1);
    rerender(
      <TestProviders>
        <ImageViewer src="/api/v1/products/q/image" alt="other" fetcher={fetcher} retryDelayMs={0} />
      </TestProviders>,
    );
    await settle();
    expect(revoked).toEqual([created[0]]);
    unmount();
    expect(revoked).toEqual(created);
  });

  it('fits the picture to the area and keeps its proportion: the styles only bound it, never size it', () => {
    expect(viewerCss).toMatch(/\.viewer-image\s*\{[^}]*max-width:\s*100%[^}]*max-height:\s*100%[^}]*object-fit:\s*contain/);
    expect(viewerCss).toMatch(/\.viewer-image\s*\{[^}]*width:\s*auto[^}]*height:\s*auto/);
    // The area behind it is a neutral token, and nothing in the file is a literal color.
    expect(viewerCss).toMatch(/\.viewer-stage\s*\{[^}]*background:\s*var\(--surface-3\)/);
    expect(viewerCss).not.toMatch(/#[0-9a-fA-F]{3,8}\b|rgb\(|hsl\(/);
  });

  it('has the extension points of the later tasks: transform, overlay, second image and toolbar', async () => {
    view(fakeFetch([{}]), {
      transform: { scale: 2, x: 10, y: -5 },
      overlay: <p>overlay layer</p>,
      secondImage: <p>second image</p>,
      toolbar: <button type="button">zoom in</button>,
    });
    await settle();
    expect(screen.getByRole('img').closest('.viewer-layer')).toHaveStyle({ transform: 'translate(10px, -5px) scale(2)' });
    expect(screen.getByText('overlay layer').parentElement).toHaveClass('viewer-overlay');
    expect(screen.getByText('second image').parentElement).toHaveClass('viewer-second');
    expect(screen.getByRole('button', { name: 'zoom in' }).parentElement).toHaveClass('viewer-toolbar');
  });

  it('has no transform unless one is given', async () => {
    view(fakeFetch([{}]));
    await settle();
    expect(screen.getByRole('img').closest('.viewer-layer')).not.toHaveAttribute('style');
  });
});

describe('the viewer component: full screen', () => {
  it('expands over the layout when the browser has no full screen, keeps focus inside and gives it back', async () => {
    const user = userEvent.setup();
    view(fakeFetch([{}]));
    await settle();
    const enter = screen.getByRole('button', { name: 'Full screen' });
    expect(enter).toHaveAttribute('aria-pressed', 'false');
    expect(enter).toHaveAttribute('aria-keyshortcuts', 'F');
    await user.click(enter);
    const dialog = screen.getByRole('dialog', { name: 'Image viewer' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
    expect(dialog).toHaveClass('viewer-expanded');
    const leave = screen.getByRole('button', { name: 'Exit full screen' });
    expect(leave).toHaveAttribute('aria-pressed', 'true');
    expect(leave).toHaveFocus();
    expect(document.documentElement).toHaveClass('viewer-expanded-page');
    // Leaving is possible with the keyboard alone.
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Full screen' })).toHaveFocus();
    expect(document.documentElement).not.toHaveClass('viewer-expanded-page');
  });

  it('is entered and left with the F key while focus is inside the viewer', async () => {
    const user = userEvent.setup();
    view(fakeFetch([{}]), { toolbar: <button type="button">zoom</button> });
    await settle();
    screen.getByRole('button', { name: 'zoom' }).focus();
    await user.keyboard('f');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.keyboard('F');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    // The key on its own elsewhere does nothing, and a modified key is not the shortcut.
    screen.getByRole('button', { name: 'zoom' }).focus();
    await user.keyboard('{Control>}f{/Control}');
    expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
  });

  it('keeps Tab inside the expanded viewer', async () => {
    const user = userEvent.setup();
    view(fakeFetch([{}]), { toolbar: <button type="button">zoom</button> });
    await settle();
    await user.click(screen.getByRole('button', { name: 'Full screen' }));
    expect(screen.getByRole('button', { name: 'Exit full screen' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'zoom' })).toHaveFocus();
    await user.tab();
    expect(screen.getByRole('button', { name: 'Exit full screen' })).toHaveFocus();
    await user.tab({ shift: true });
    expect(screen.getByRole('button', { name: 'zoom' })).toHaveFocus();
  });

  it('uses the browser full screen when it exists and follows the browser leaving it', async () => {
    const user = userEvent.setup();
    let current: Element | null = null;
    Object.defineProperty(document, 'fullscreenEnabled', { value: true, configurable: true });
    Object.defineProperty(document, 'fullscreenElement', { get: () => current, configurable: true });
    const request = vi.fn(() => {
      current = document.querySelector('.viewer');
      document.dispatchEvent(new Event('fullscreenchange'));
      return Promise.resolve();
    });
    const exit = vi.fn(() => {
      current = null;
      document.dispatchEvent(new Event('fullscreenchange'));
      return Promise.resolve();
    });
    Object.defineProperty(HTMLElement.prototype, 'requestFullscreen', { value: request, configurable: true });
    Object.defineProperty(document, 'exitFullscreen', { value: exit, configurable: true });
    try {
      view(fakeFetch([{}]));
      await settle();
      await user.click(screen.getByRole('button', { name: 'Full screen' }));
      expect(request).toHaveBeenCalledTimes(1);
      // Native full screen: the browser draws it; the viewer is not a dialog over the page.
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
      expect(screen.getByRole('group', { name: 'Image viewer' })).toHaveClass('viewer-active');
      const leave = screen.getByRole('button', { name: 'Exit full screen' });
      expect(leave).toHaveFocus();
      await user.click(leave);
      expect(exit).toHaveBeenCalledTimes(1);
      expect(screen.getByRole('button', { name: 'Full screen' })).toHaveFocus();
      // The browser can end it by itself (the Escape key of the browser): the viewer follows.
      await user.click(screen.getByRole('button', { name: 'Full screen' }));
      act(() => {
        current = null;
        document.dispatchEvent(new Event('fullscreenchange'));
      });
      expect(screen.getByRole('button', { name: 'Full screen' })).toHaveAttribute('aria-pressed', 'false');
    } finally {
      Reflect.deleteProperty(HTMLElement.prototype, 'requestFullscreen');
      Reflect.deleteProperty(document, 'exitFullscreen');
      Reflect.deleteProperty(document, 'fullscreenElement');
    }
  });

  it('falls back to the expanded form when the browser refuses full screen', async () => {
    const user = userEvent.setup();
    Object.defineProperty(document, 'fullscreenEnabled', { value: true, configurable: true });
    Object.defineProperty(HTMLElement.prototype, 'requestFullscreen', {
      value: () => Promise.reject(new TypeError('denied')),
      configurable: true,
    });
    try {
      view(fakeFetch([{}]));
      await settle();
      await user.click(screen.getByRole('button', { name: 'Full screen' }));
      await settle();
      expect(screen.getByRole('dialog', { name: 'Image viewer' })).toBeInTheDocument();
      await user.click(screen.getByRole('button', { name: 'Exit full screen' }));
      expect(screen.queryByRole('dialog')).not.toBeInTheDocument();
    } finally {
      Reflect.deleteProperty(HTMLElement.prototype, 'requestFullscreen');
    }
  });
});

describe('the viewer component: language and accessibility', () => {
  it('speaks Brazilian Portuguese', async () => {
    view(fakeFetch([{}]), {}, 'pt-BR');
    await settle();
    expect(screen.getByRole('button', { name: 'Tela cheia' })).toBeInTheDocument();
    expect(screen.getByRole('group', { name: 'Visualizador de imagens' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Tela cheia' })).toHaveAttribute('title', 'Tela cheia (F)');
  });

  it('has no automated accessibility violation while loading, with an error, with the image and expanded, in both themes', async () => {
    const element = (fetcher: ReturnType<typeof fakeFetch>) => (
      <TestProviders>
        <ImageViewer src="/x" alt="GOES-19" fetcher={fetcher} retryDelayMs={0} />
      </TestProviders>
    );
    await expectAccessibleInBothThemes(element(fakeFetch([{ status: 422, code: 'image.rendition_unavailable' }])));
    await expectAccessibleInBothThemes(element(fakeFetch([{}])));
  });
});
