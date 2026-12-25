// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { beforeEach, describe, expect, it } from 'vitest';

import { Can, PermissionsProvider } from '../app/permissions';
import { routes } from '../app/routes';
import { applyTheme } from '../app/theme';
import { accessibilityViolations } from '../test/axe';
import { installMatchMedia, setNarrow } from '../test/matchMedia';
import { MENU_STORAGE_KEY, parseCollapsed } from './menuState';
import { TestProviders } from '../test/providers';

function renderAt(path = '/', granted?: ReadonlySet<string>) {
  const router = createMemoryRouter(routes, { initialEntries: [path] });
  const app = <RouterProvider router={router} />;
  const view = render(
    <TestProviders>{granted === undefined ? app : <PermissionsProvider granted={granted}>{app}</PermissionsProvider>}</TestProviders>,
  );
  return { router, ...view };
}

const menu = () => screen.getByRole('navigation', { name: 'Main menu' });
/** The links to modules: the version in the footer leads out of the application. */
const moduleLinks = () =>
  within(menu())
    .getAllByRole('link')
    .filter((link) => link.getAttribute('target') !== '_blank');

beforeEach(() => {
  window.localStorage.clear();
  // The menu of the Advanced mode lists every module; the Simple one has its own test below.
  window.localStorage.setItem('swr.interfaceMode', 'advanced');
  installMatchMedia(false);
  applyTheme('light');
});

describe('menu', () => {
  it('lists only the simple modules on a screen opened by its address in a fresh browser, which is in the Simple mode', async () => {
    window.localStorage.clear();
    const user = userEvent.setup();
    renderAt('/account');
    for (const group of ['Reception', 'Images', 'System']) {
      await user.click(within(menu()).getByRole('button', { name: group }));
    }
    expect(moduleLinks().map((link) => link.textContent)).toEqual([
      'Dashboard',
      // Task 263: the only simple module of the Reception group.
      'Antenna Alignment',
      'Latest Images',
      'Image Gallery',
      'Image Animation',
      'Product Catalog',
      // Task 340: both modes switch the rules of the enhanced products on or off.
      'Enhanced Product Rules',
      'Configuration',
      // Task 173: securing the station and its users is not an advanced task.
      'Administration',
      // Task 316: the operator reads and acknowledges alerts in both modes.
      'Alerts',
    ]);
    // A group with no simple module disappears.
    expect(within(menu()).queryByRole('button', { name: 'Processing' })).toBeNull();
  });

  it('shows the twenty-one modules with a menu item in the five groupings', async () => {
    const user = userEvent.setup();
    renderAt('/sdr-manager');
    for (const group of ['Processing', 'Images', 'System']) {
      await user.click(within(menu()).getByRole('button', { name: group }));
    }
    expect(moduleLinks()).toHaveLength(21);
    expect(within(menu()).getByRole('button', { name: 'Reception' })).toBeInTheDocument();
  });

  it('marks the active item with aria-current="page" and opens the group of the current page', () => {
    renderAt('/logs');
    expect(within(menu()).getByRole('link', { name: 'Logs' })).toHaveAttribute('aria-current', 'page');
    expect(moduleLinks().filter((l) => l.getAttribute('aria-current') === 'page')).toHaveLength(1);
    expect(within(menu()).getByRole('button', { name: 'System' })).toHaveAttribute('aria-expanded', 'true');
    expect(within(menu()).getByRole('button', { name: 'Reception' })).toHaveAttribute('aria-expanded', 'false');
    expect(within(menu()).queryByRole('link', { name: 'SDR Manager' })).toBeNull();
  });

  it('keeps the dashboard active on the index route', () => {
    renderAt('/');
    expect(within(menu()).getByRole('link', { name: 'Dashboard' })).toHaveAttribute('aria-current', 'page');
  });

  it('toggles groups by button and opens the group of a page reached by navigation', async () => {
    const user = userEvent.setup();
    const { router } = renderAt('/logs');
    await user.click(within(menu()).getByRole('button', { name: 'Reception' }));
    expect(within(menu()).getByRole('link', { name: 'Spectrum Analyzer' })).toBeInTheDocument();
    await user.click(within(menu()).getByRole('button', { name: 'Reception' }));
    expect(within(menu()).queryByRole('link', { name: 'Spectrum Analyzer' })).toBeNull();
    await user.click(within(menu()).getByRole('button', { name: 'Processing' }));
    await user.click(within(menu()).getByRole('link', { name: 'Plugin Manager' }));
    expect(router.state.location.pathname).toBe('/plugin-manager');
    expect(within(menu()).getByRole('link', { name: 'Plugin Manager' })).toHaveAttribute('aria-current', 'page');
  });

  it('opens the group of the page when the address changes elsewhere', async () => {
    const { router } = renderAt('/logs');
    expect(within(menu()).getByRole('button', { name: 'Images' })).toHaveAttribute('aria-expanded', 'false');
    await router.navigate('/image-gallery');
    await waitFor(() => {
      expect(within(menu()).getByRole('button', { name: 'Images' })).toHaveAttribute('aria-expanded', 'true');
    });
  });

  it('gives only the icon the color of the group; the text stays neutral', () => {
    renderAt('/sdr-manager');
    const link = within(menu()).getByRole('link', { name: 'SDR Manager' });
    expect(link.querySelector('.nav-icon')).toHaveClass('accent-success');
    expect(link).not.toHaveClass('accent-success');
    expect(link.querySelector('.nav-label')?.className).not.toMatch(/accent/);
    expect(within(menu()).getByRole('link', { name: 'Dashboard' }).querySelector('.nav-icon')).toHaveClass('accent-info');
    expect(within(menu()).getByRole('button', { name: 'System' }).querySelector('.nav-icon')).toHaveClass('accent-identity');
  });

  it('shows no account or sign out', () => {
    renderAt('/');
    expect(screen.queryByText(/sign out/i)).toBeNull();
  });

  it('shows the brand with the product name', () => {
    renderAt('/');
    expect(within(menu()).getByText('SatWebReceiver')).toBeInTheDocument();
    expect(within(menu()).getByText('Weather satellites')).toBeInTheDocument();
  });
});

describe('collapse', () => {
  it('toggles to icons only, persists, and shows the name as tooltip', async () => {
    const user = userEvent.setup();
    const first = renderAt('/');
    expect(document.querySelector('.app-shell')).not.toHaveClass('menu-collapsed');
    expect(within(menu()).getByRole('link', { name: 'Dashboard' })).not.toHaveAttribute('title');
    await user.click(screen.getByRole('button', { name: 'Collapse menu' }));
    expect(document.querySelector('.app-shell')).toHaveClass('menu-collapsed');
    expect(window.localStorage.getItem(MENU_STORAGE_KEY)).toBe('collapsed');
    expect(within(menu()).getByRole('link', { name: 'Dashboard' })).toHaveAttribute('title', 'Dashboard');
    first.unmount();
    renderAt('/');
    expect(document.querySelector('.app-shell')).toHaveClass('menu-collapsed');
    await user.click(screen.getByRole('button', { name: 'Expand menu' }));
    expect(document.querySelector('.app-shell')).not.toHaveClass('menu-collapsed');
    expect(window.localStorage.getItem(MENU_STORAGE_KEY)).toBe('expanded');
  });

  it('falls back to expanded for an invalid stored value', () => {
    window.localStorage.setItem(MENU_STORAGE_KEY, 'sideways');
    expect(parseCollapsed('sideways')).toBe(false);
    renderAt('/');
    expect(document.querySelector('.app-shell')).not.toHaveClass('menu-collapsed');
  });

  it('keeps every item reachable while collapsed', () => {
    window.localStorage.setItem(MENU_STORAGE_KEY, 'collapsed');
    renderAt('/');
    expect(moduleLinks()).toHaveLength(21);
  });

  it('is ignored in the drawer, which is always expanded and has no collapse button', async () => {
    window.localStorage.setItem(MENU_STORAGE_KEY, 'collapsed');
    setNarrow(true);
    const user = userEvent.setup();
    renderAt('/logs');
    expect(document.querySelector('.app-shell')).not.toHaveClass('menu-collapsed');
    await user.click(screen.getByRole('button', { name: 'Open menu' }));
    const drawer = screen.getByRole('dialog');
    expect(within(drawer).queryByRole('button', { name: 'Expand menu' })).toBeNull();
    expect(within(drawer).queryByRole('button', { name: 'Collapse menu' })).toBeNull();
    expect(within(drawer).getByRole('link', { name: 'Logs' })).not.toHaveAttribute('title');
  });
});

describe('permissions', () => {
  it('shows every module when every permission is granted', async () => {
    const user = userEvent.setup();
    renderAt('/sdr-manager');
    for (const group of ['Processing', 'Images', 'System']) {
      await user.click(within(menu()).getByRole('button', { name: group }));
    }
    expect(moduleLinks()).toHaveLength(21);
  });

  it('shows only the permitted modules and hides a group with none', async () => {
    const user = userEvent.setup();
    renderAt('/', new Set(['dashboard.view', 'monitor.view']));
    for (const group of ['Reception', 'Processing', 'Images']) {
      expect(within(menu()).queryByRole('button', { name: group })).toBeNull();
    }
    await user.click(within(menu()).getByRole('button', { name: 'System' }));
    expect(moduleLinks().map((link) => link.textContent)).toEqual(['Dashboard', 'System Monitor']);
  });

  it('shows the No permission state on a module opened by its address without the permission', async () => {
    renderAt('/configuration', new Set(['dashboard.view']));
    expect(await screen.findByText('No permission')).toBeInTheDocument();
    expect(screen.getByText(/does not have permission to use this module/)).toBeInTheDocument();
    expect(await accessibilityViolations(document.documentElement)).toEqual([]);
  });

  it('renders a control only with its permission', () => {
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['sdr.view'])}>
          <Can permission="sdr.control">
            <button type="button">Connect</button>
          </Can>
          <Can permission="sdr.view">
            <button type="button">Details</button>
          </Can>
        </PermissionsProvider>
      </TestProviders>,
    );
    expect(screen.queryByRole('button', { name: 'Connect' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Details' })).toBeInTheDocument();
  });
});

describe('footer', () => {
  it('changes the language and remembers it', async () => {
    const user = userEvent.setup();
    renderAt('/logs');
    await user.selectOptions(screen.getByRole('combobox', { name: 'Language' }), 'pt-BR');
    expect(screen.getByRole('combobox', { name: 'Idioma' })).toHaveValue('pt-BR');
    const portugueseMenu = screen.getByRole('navigation', { name: 'Menu principal' });
    expect(within(portugueseMenu).getByRole('button', { name: 'Sistema' })).toBeInTheDocument();
    // Module names are the same in both languages.
    expect(within(portugueseMenu).getByRole('link', { name: 'Logs' })).toBeInTheDocument();
    expect(document.documentElement.lang).toBe('pt-BR');
    expect(window.localStorage.getItem('swr.language')).toBe('pt-BR');
  });

  it('toggles the theme and remembers it', async () => {
    const user = userEvent.setup();
    renderAt('/');
    await user.click(screen.getByRole('button', { name: 'Switch to the dark theme' }));
    expect(document.documentElement.dataset.theme).toBe('dark');
    expect(window.localStorage.getItem('swr.theme')).toBe('dark');
    await user.click(screen.getByRole('button', { name: 'Switch to the light theme' }));
    expect(document.documentElement.dataset.theme).toBe('light');
  });

  it('shows the version of the application, injected at build time', () => {
    renderAt('/');
    expect(within(menu()).getByText(`Version ${__APP_VERSION__}`)).toBeInTheDocument();
    expect(__APP_VERSION__).toMatch(/^\d+\.\d+\.\d+$/);
  });
});

describe('accessibility', () => {
  it.each([
    ['expanded', false, false],
    ['collapsed', true, false],
    ['drawer', false, true],
  ])('has no violations when the rail is %s, in both themes', async (_name, collapsed, drawer) => {
    document.title = 'SatWebReceiver';
    for (const theme of ['light', 'dark'] as const) {
      window.localStorage.clear();
      if (collapsed) window.localStorage.setItem(MENU_STORAGE_KEY, 'collapsed');
      installMatchMedia(drawer);
      applyTheme(theme);
      const { unmount } = renderAt('/sdr-manager');
      if (drawer) await userEvent.setup().click(screen.getByRole('button', { name: 'Open menu' }));
      expect(await accessibilityViolations(document.documentElement), theme).toEqual([]);
      unmount();
    }
  });
});
