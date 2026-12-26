// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen } from '@testing-library/react';
import { afterEach, describe, expect, it, vi } from 'vitest';

import { I18nProvider } from '../i18n/I18nProvider';
import { ProgressPicture } from './ProgressPicture';

vi.unmock('../components/ProgressPicture');
vi.unmock('./ProgressPicture');

afterEach(() => {
  vi.useRealTimers();
  vi.unstubAllGlobals();
});

const show = (onError?: () => void) =>
  render(
    <I18nProvider>
      <ProgressPicture src="/picture" alt="Earth" {...(onError === undefined ? {} : { onError })} />
    </I18nProvider>,
  );

describe('ProgressPicture', () => {
  it('asks again for a picture still being made, says how much has arrived and then shows it', async () => {
    vi.useFakeTimers();
    let feed!: ReadableStreamDefaultController<Uint8Array>;
    const body = new ReadableStream<Uint8Array>({
      start: (controller) => {
        feed = controller;
      },
    });
    const fetcher = vi
      .fn()
      .mockResolvedValueOnce(new Response(null, { status: 503 }))
      .mockResolvedValueOnce(new Response(body, { headers: { 'content-length': '4' } }));
    vi.stubGlobal('fetch', fetcher);
    vi.stubGlobal('URL', Object.assign(URL, { createObjectURL: () => 'blob:picture', revokeObjectURL: () => undefined }));
    show();
    expect(screen.getByRole('status').textContent).toBe('Loading 0%');
    await act(() => vi.advanceTimersByTimeAsync(1_000));
    await act(async () => {
      feed.enqueue(new Uint8Array(1));
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByRole('status').textContent).toBe('Loading 25%');
    await act(async () => {
      feed.close();
      await vi.advanceTimersByTimeAsync(0);
    });
    expect(screen.getByRole('img').getAttribute('src')).toBe('blob:picture');
    expect(fetcher).toHaveBeenCalledTimes(2);
  });

  it('tells when the picture will not come', async () => {
    vi.stubGlobal('fetch', vi.fn().mockResolvedValue(new Response(null, { status: 404 })));
    const failed = vi.fn();
    show(failed);
    await vi.waitFor(() => {
      expect(failed).toHaveBeenCalled();
    });
  });
});
