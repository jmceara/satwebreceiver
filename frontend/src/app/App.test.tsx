// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import indexHtml from '../../index.html?raw';
import { accessibilityViolations } from '../test/axe';
import { routes } from './routes';
import { installMatchMedia } from '../test/matchMedia';
import { TestProviders } from '../test/providers';

function renderApplication() {
  return render(
    <TestProviders mode="advanced">
      <RouterProvider router={createMemoryRouter(routes)} />
    </TestProviders>,
  );
}

describe('application', () => {
  beforeEach(() => {
    // The Dashboard asks the backend for the system information; there is none in this test.
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
    installMatchMedia();
    return () => {
      vi.unstubAllGlobals();
    };
  });

  it('shows the layout with the Dashboard as the index page', async () => {
    renderApplication();
    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    // The widgets of the dashboard are loaded on demand.
    expect(await screen.findByRole('heading', { level: 2, name: 'Station story' })).toBeInTheDocument();
    expect(document.title).toBe('Dashboard · SatWebReceiver');
  });

  it('has no automated accessibility violations', async () => {
    renderApplication();
    expect(await accessibilityViolations(document.documentElement)).toEqual([]);
  });
});

describe('index.html', () => {
  const page = new DOMParser().parseFromString(indexHtml, 'text/html');

  it('declares a language and a title', () => {
    expect(page.documentElement.getAttribute('lang')).toBe('en');
    expect(page.title).toBe('SatWebReceiver');
  });

  it('has no inline script or inline style, so a strict content security policy applies', () => {
    const inlineScripts = [...page.querySelectorAll('script')].filter((s) => !s.hasAttribute('src'));
    expect(inlineScripts).toHaveLength(0);
    expect(page.querySelectorAll('style')).toHaveLength(0);
    expect(page.querySelectorAll('[style]')).toHaveLength(0);
  });
});
