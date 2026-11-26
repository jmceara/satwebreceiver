// SPDX-License-Identifier: GPL-3.0-or-later

import { render, waitFor } from '@testing-library/react';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { InterfaceMode } from '../shared/interfaceMode';
import { TestProviders } from '../test/providers';
import { routes } from './routes';

function open(address: string, mode?: InterfaceMode) {
  const router = createMemoryRouter(routes, { initialEntries: [address] });
  render(
    <TestProviders mode={mode}>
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

describe('the address of a new reception in Configuration (task 330)', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
    return () => {
      vi.unstubAllGlobals();
    };
  });

  it('opens the New reception dialog of the Pipeline Manager in the Advanced mode', async () => {
    const router = open('/configuration?section=pipelines&new=reception', 'advanced');
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/pipeline-manager');
    });
    expect(router.state.location.search).toBe('?new=reception');
  });

  it('keeps the simple Reception setup of Configuration in the Simple mode', () => {
    const router = open('/configuration?section=pipelines&new=reception', 'simple');
    expect(router.state.location.pathname).toBe('/configuration');
  });
});

describe('the item routes of the collection screens (task 338)', () => {
  beforeEach(() => {
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
    return () => {
      vi.unstubAllGlobals();
    };
  });

  it.each(['/satellite-manager/goes-19/transmissions', '/sdr-manager/rtl-0/settings', '/plugin-manager/goes-hrit', '/pipeline-manager/main/stages'])(
    'opens %s on its screen, not on the page that is not found',
    (address) => {
      const router = open(address, 'advanced');
      expect(router.state.location.pathname).toBe(address);
      expect(router.state.matches.at(-1)?.route.path).toMatch(/:item\?\/:section\?$/u);
    },
  );
});
