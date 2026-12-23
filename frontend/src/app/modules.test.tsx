// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, fireEvent, render, screen, within } from '@testing-library/react';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { beforeEach, describe, expect, it } from 'vitest';

import { CATALOGS } from '../i18n/catalog';
import { GROUPS, MODULES, entriesOfGroup, visibleModules, type ModuleEntry } from './modules';
import { ModulePage } from './ModulePage';
import { PERMISSIONS } from './permissions';
import { routes } from './routes';
import { MODULE_MODES, type InterfaceMode } from '../shared/interfaceMode';
import { TestProviders } from '../test/providers';

const ALL: ReadonlySet<string> = new Set<string>(PERMISSIONS);
/** The permissions of the viewer role (`docs/security/authorization.md#roles`). */
const VIEWER: ReadonlySet<string> = new Set([
  'dashboard.view',
  'sdr.view',
  'spectrum.view',
  'antenna.view',
  'satellites.view',
  'plugins.view',
  'pipelines.view',
  'images.view',
  'receptions.view',
  'monitor.view',
]);

beforeEach(() => {
  window.localStorage.clear();
});

describe('module registry', () => {
  it('has exactly twenty-four modules with route, icon, label, group and order', () => {
    expect(MODULES).toHaveLength(24);
    for (const module of MODULES) {
      expect(module.path.startsWith('/')).toBe(true);
      expect(module.icon, module.id).toBeDefined();
      expect(CATALOGS.en.has(module.labelKey), module.id).toBe(true);
      expect(GROUPS.some((g) => g.id === module.group), module.id).toBe(true);
      expect(module.order).toBeGreaterThan(0);
    }
  });

  it('has unique ids, routes and icons, and lowercase hyphenated paths', () => {
    expect(new Set(MODULES.map((m) => m.id)).size).toBe(24);
    expect(new Set(MODULES.map((m) => m.path)).size).toBe(24);
    expect(new Set(MODULES.map((m) => m.icon)).size).toBe(24);
    for (const module of MODULES) expect(module.path).toMatch(/^\/([a-z]+(-[a-z]+)*)?$/);
  });

  it('has the groups, colors and modules of docs/frontend/navigation.md', () => {
    const summary = GROUPS.map((g) => [
      g.id,
      g.accent,
      MODULES.filter((m) => m.group === g.id)
        .sort((a, b) => a.order - b.order)
        .map((m) => m.id),
    ]);
    expect(summary).toEqual([
      ['top', 'info', ['dashboard']],
      ['reception', 'success', ['sdr-manager', 'spectrum-analyzer', 'antenna-alignment', 'reception-history', 'reception-quality', 'text-search']],
      ['processing', 'attention', ['satellite-manager', 'plugin-manager', 'pipeline-manager']],
      ['images', 'info', ['latest-images', 'image-gallery', 'image-viewer', 'image-comparison', 'image-animation', 'product-catalog', 'image-enhancement', 'enhanced-product-rules']],
      ['system', 'identity', ['system-monitor', 'logs', 'configuration', 'administration', 'retention-policies', 'alerts']],
    ]);
  });

  it('has every module delivered: none is left in the Not Implemented state (task 156 delivered the last one, logs)', () => {
    expect(MODULES.filter((m) => m.state !== 'notImplemented').map((m) => [m.id, m.state])).toEqual([
      ['dashboard', 'available'],
      ['sdr-manager', 'available'],
      ['spectrum-analyzer', 'available'],
      ['antenna-alignment', 'available'],
      ['reception-history', 'available'],
      ['reception-quality', 'available'],
      ['text-search', 'available'],
      ['satellite-manager', 'available'],
      ['plugin-manager', 'available'],
      ['pipeline-manager', 'available'],
      ['latest-images', 'available'],
      ['image-gallery', 'available'],
      ['image-viewer', 'available'],
      ['image-comparison', 'available'],
      ['image-animation', 'available'],
      ['product-catalog', 'available'],
      ['image-enhancement', 'available'],
      ['enhanced-product-rules', 'available'],
      ['system-monitor', 'available'],
      ['logs', 'available'],
      ['configuration', 'available'],
      ['administration', 'available'],
      ['retention-policies', 'available'],
      ['alerts', 'available'],
    ]);
  });

  it('has a translation of every group name in both languages', () => {
    for (const group of GROUPS) {
      if (group.labelKey === null) continue;
      expect(CATALOGS.en.has(group.labelKey)).toBe(true);
      expect(CATALOGS['pt-BR'].has(group.labelKey)).toBe(true);
    }
  });
});

describe('permission filtering', () => {
  // In the Advanced mode the interface mode filters nothing, so these cases test the permissions alone.
  const open: ModuleEntry = { ...(MODULES[0] as ModuleEntry), permission: null };
  const hidden: ModuleEntry = { ...(MODULES[2] as ModuleEntry), inMenu: false };
  const sample = [open, MODULES[1] as ModuleEntry, hidden];

  it('gives every module a permission of the catalog (authorization.md#menu)', () => {
    for (const module of MODULES) {
      expect(PERMISSIONS, module.id).toContain(module.permission);
    }
  });

  it('hides an item whose permission is not granted and keeps those without one', () => {
    expect(visibleModules(sample, new Set(), 'advanced').map((m) => m.id)).toEqual(['dashboard']);
  });

  it('shows the item once the permission is granted', () => {
    expect(visibleModules(sample, new Set(['sdr.view']), 'advanced').map((m) => m.id)).toEqual(['dashboard', 'sdr-manager']);
  });

  it('leaves out entries without a menu item', () => {
    // The image viewer is reached from the gallery and has no menu item (task 090); nor has Image Enhancement, which
    // works on one image reached from the viewer (task 271).
    expect(visibleModules(MODULES, ALL, 'advanced')).toHaveLength(21);
    expect(visibleModules(MODULES, ALL, 'advanced').map((m) => m.id)).not.toContain('image-viewer');
    expect(visibleModules(MODULES, ALL, 'advanced').map((m) => m.id)).not.toContain('image-enhancement');
    expect(visibleModules([hidden], ALL, 'advanced')).toEqual([]);
  });

  it('returns no entries for a group with nothing visible, and the others in order', () => {
    expect(entriesOfGroup(visibleModules(MODULES, new Set(['dashboard.view']), 'advanced'), 'system')).toEqual([]);
    // A viewer sees the system monitor, not the logs, the configuration or the administration.
    expect(entriesOfGroup(visibleModules(MODULES, VIEWER, 'advanced'), 'system').map((m) => m.id)).toEqual(['system-monitor']);
    expect(entriesOfGroup(visibleModules(MODULES, ALL, 'advanced'), 'system').map((m) => m.id)).toEqual([
      'system-monitor',
      'logs',
      'configuration',
      'administration',
      'retention-policies',
      'alerts',
    ]);
  });
});

describe('interface mode', () => {
  it('gives every module the mode of the registry, and the registry lists exactly the modules', () => {
    for (const module of MODULES) {
      expect(['simple', 'advanced'], module.id).toContain(module.mode);
      expect(module.mode, module.id).toBe(MODULE_MODES[module.id]);
    }
    expect(Object.keys(MODULE_MODES).sort()).toEqual(MODULES.map((m) => m.id).sort());
  });

  it('lists only the simple modules in the menu of the Simple mode, and all of them in the Advanced one', () => {
    expect(visibleModules(MODULES, ALL, 'simple').map((m) => m.id)).toEqual([
      'dashboard',
      // Task 263: the station and the antenna alignment are essential, so they are simple.
      'antenna-alignment',
      'latest-images',
      'image-gallery',
      'image-animation',
      'product-catalog',
      // Task 340: both modes switch the rules of the enhanced products on or off.
      'enhanced-product-rules',
      'configuration',
      // Task 173: securing the station and its users is not an advanced task.
      'administration',
      // Task 316: the operator reads and acknowledges alerts in both modes.
      'alerts',
    ]);
    expect(visibleModules(MODULES, ALL, 'advanced')).toHaveLength(21);
  });

  function renderIn(path: string, mode: InterfaceMode) {
    render(
      <TestProviders mode={mode}>
        <RouterProvider router={createMemoryRouter(routes, { initialEntries: [path] })} />
      </TestProviders>,
    );
  }

  it('opens an advanced module from its address in the Simple mode, under the banner that turns the mode on', async () => {
    renderIn('/logs', 'simple');
    const menu = screen.getByRole('navigation', { name: 'Main menu' });
    expect(menu).not.toHaveTextContent('Logs');
    expect(screen.getByText('Advanced screen')).toBeInTheDocument();
    // The screen itself is there, with its tabs: nothing is hidden or redirected.
    expect(screen.getByRole('heading', { level: 1, name: 'Logs' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Live' })).toBeInTheDocument();
    fireEvent.click(screen.getByRole('button', { name: 'Turn on Advanced mode' }));
    // The menu lists it now, and its group opens because it holds the current page.
    expect(await within(menu).findByRole('link', { name: 'Logs' })).toHaveAttribute('aria-current', 'page');
    expect(screen.queryByText('Advanced screen')).toBeNull();
    expect(window.localStorage.getItem('swr.interfaceMode')).toBe('advanced');
  });

  it('shows no banner on a simple module, nor on any module in the Advanced mode', () => {
    renderIn('/product-catalog', 'simple');
    expect(screen.queryByText('Advanced screen')).toBeNull();
    cleanup();
    // Task 263: Antenna Alignment is in the menu of the Simple mode and opens without the banner.
    renderIn('/antenna-alignment', 'simple');
    expect(screen.getByRole('heading', { level: 1, name: 'Antenna Alignment' })).toBeInTheDocument();
    expect(within(screen.getByRole('navigation', { name: 'Main menu' })).getByRole('link', { name: 'Antenna Alignment' })).toHaveAttribute(
      'aria-current',
      'page',
    );
    expect(screen.queryByText('Advanced screen')).toBeNull();
    cleanup();
    renderIn('/logs', 'advanced');
    expect(screen.queryByText('Advanced screen')).toBeNull();
  });
});

describe('routes', () => {
  function renderAt(path: string) {
    render(
      <TestProviders>
        <RouterProvider router={createMemoryRouter(routes, { initialEntries: [path] })} />
      </TestProviders>,
    );
  }

  it('are generated from the registry: one per module plus the account page and the not found route, nothing else', () => {
    const children = routes[0]?.children ?? [];
    const paths = children.map((c) => (c.index === true ? '/' : `/${c.path ?? ''}`));
    // The old address of the waterfall redirects to the analyzer (task 271). A collection screen takes an
    // optional item and section (task 325); a module with routed tabs takes the tab first (task 341).
    const expected = MODULES.map((m) =>
      m.tabbed ? `${m.path}/:tab?/:item?/:section?` : m.collection ? `${m.path}/:item?/:section?` : m.path,
    );
    expect(paths.sort()).toEqual([...expected, '/account', '/*', '/waterfall'].sort());
  });

  it('opens a plugin and a section of the Plugin Manager from its address (task 325)', () => {
    const router = createMemoryRouter(routes, { initialEntries: ['/plugin-manager/goes-hrit/capabilities'] });
    expect(router.state.matches.at(-1)?.params).toEqual({ item: 'goes-hrit', section: 'capabilities' });
    expect(router.state.matches.at(-1)?.route.path).toBe('plugin-manager/:item?/:section?');
  });

  it('opens a satellite and a section of the Satellite tab of Antenna Alignment from its address (task 341)', () => {
    const router = createMemoryRouter(routes, { initialEntries: ['/antenna-alignment/satellite/goes-19/elements'] });
    expect(router.state.matches.at(-1)?.params).toEqual({ tab: 'satellite', item: 'goes-19', section: 'elements' });
    expect(router.state.matches.at(-1)?.route.path).toBe('antenna-alignment/:tab?/:item?/:section?');
  });

  it('keeps the old addresses working: the waterfall opens the spectrum analyzer, an enhancement of no image opens the gallery (task 271)', () => {
    const waterfall = createMemoryRouter(routes, { initialEntries: ['/waterfall'] });
    render(
      <TestProviders mode="advanced">
        <RouterProvider router={waterfall} />
      </TestProviders>,
    );
    expect(waterfall.state.location.pathname).toBe('/spectrum-analyzer');
    cleanup();
    const bare = createMemoryRouter(routes, { initialEntries: ['/image-enhancement?page=2'] });
    render(
      <TestProviders mode="advanced">
        <RouterProvider router={bare} />
      </TestProviders>,
    );
    expect(bare.state.location.pathname).toBe('/image-gallery');
    expect(bare.state.location.search).toBe('?page=2');
    cleanup();
    // An enhancement of an image stays where it is.
    const image = createMemoryRouter(routes, { initialEntries: [`/image-enhancement?product=${'a'.repeat(32)}`] });
    render(
      <TestProviders mode="advanced">
        <RouterProvider router={image} />
      </TestProviders>,
    );
    expect(image.state.location.pathname).toBe('/image-enhancement');
  });

  it('shows the Not Implemented screen of a module that has no delivered screen', () => {
    // Every module of the registry is delivered now: the screen is checked with one that is not.
    const module: ModuleEntry = { ...(MODULES[0] as ModuleEntry), labelKey: 'modules.logs', state: 'notImplemented' };
    render(
      <TestProviders>
        <ModulePage module={module} />
      </TestProviders>,
    );
    const name = CATALOGS.en.get(module.labelKey) as string;
    expect(screen.getByRole('heading', { level: 1, name })).toBeInTheDocument();
    expect(screen.getByText('This module is not available in this version.')).toBeInTheDocument();
    // The empty state and the standard state badge of task 026.
    expect(document.querySelector('.empty-state')).not.toBeNull();
    expect(screen.getByText('Not Implemented')).toHaveClass('badge', 'dashed');
    // Nothing of the future module is simulated: a header and one card, no fields or charts.
    expect(document.querySelectorAll('input, select, textarea, canvas, table')).toHaveLength(0);
  });

  it('builds the breadcrumb from the registry', () => {
    renderAt('/logs');
    const trail = screen.getByRole('navigation', { name: 'Breadcrumb' });
    expect(trail).toHaveTextContent('Dashboard');
    expect(trail).toHaveTextContent('Logs');
  });

  it('shows the not found page inside the shell for an unknown route', () => {
    renderAt('/does-not-exist');
    expect(screen.getByRole('heading', { level: 1, name: 'Page not found' })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Main menu' })).toBeInTheDocument();
    expect(document.title).toBe('Page not found · SatWebReceiver');
  });
});
