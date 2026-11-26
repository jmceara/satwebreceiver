// SPDX-License-Identifier: GPL-3.0-or-later

import { render, waitFor } from '@testing-library/react';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { TestProviders } from '../test/providers';
import { routes } from './routes';

function open(address: string) {
  const router = createMemoryRouter(routes, { initialEntries: [address] });
  render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  return router;
}

describe('the address of one receiver in Configuration (task 328)', () => {
  beforeEach(() => {
    // The screens ask the backend for their data; there is none in this test.
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
    return () => {
      vi.unstubAllGlobals();
    };
  });

  it('opens the Settings of that receiver in Receivers', async () => {
    const router = open('/configuration?section=sdr&receiver=rtlsdr%3Asn%3A0042');
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/sdr-manager/rtlsdr%3Asn%3A0042/settings');
    });
    expect(router.state.location.search).toBe('');
  });

  it('keeps the SDR section of Configuration for an address that names no receiver', () => {
    const router = open('/configuration?section=sdr');
    expect(router.state.location.pathname).toBe('/configuration');
    expect(router.state.location.search).toBe('?section=sdr');
  });
});
