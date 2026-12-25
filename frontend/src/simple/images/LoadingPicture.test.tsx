// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { afterEach, expect, it, vi } from 'vitest';

import { I18nProvider } from '../../i18n/I18nProvider';
import { LoadingPicture } from './LoadingPicture';

afterEach(() => vi.unstubAllGlobals());

it('says how much of the large picture has arrived and then shows it', async () => {
  let stream!: ReadableStreamDefaultController<Uint8Array>;
  const body = new ReadableStream<Uint8Array>({
    start: (controller) => {
      stream = controller;
    },
  });
  vi.stubGlobal('fetch', vi.fn(() => Promise.resolve(new Response(body, { headers: { 'content-length': '2000000' } }))));
  URL.createObjectURL = () => 'blob:whole';
  URL.revokeObjectURL = () => undefined;
  const { container } = render(
    <I18nProvider>
      <LoadingPicture src="/large" light="/light" />
    </I18nProvider>,
  );

  stream.enqueue(new Uint8Array(500_000));
  expect(await screen.findByText('Loading: 0.5 of 2.0 MB (25%)')).toBeInTheDocument();
  expect(container.querySelector('img')).toHaveAttribute('src', '/light');

  stream.enqueue(new Uint8Array(1_500_000));
  stream.close();
  await vi.waitFor(() => expect(container.querySelector('img')).toHaveAttribute('src', 'blob:whole'));
  expect(screen.queryByRole('progressbar')).toBeNull();
});
