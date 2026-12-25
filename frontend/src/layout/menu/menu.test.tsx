// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter, type RouteObject } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { AppLayout } from '../../app/AppLayout';
import { MODULES } from '../../app/modules';
import { PERMISSIONS } from '../../app/permissions';
import { SessionContext, type Session } from '../../app/session';
import type { UiPreferencesClient } from '../../api/uiPreferences';
import { PreferencesService } from '../../shared/preferences';
import { PreferencesContext } from '../../shared/preferences/context';
import { accessibilityViolations } from '../../test/axe';
import { installMatchMedia } from '../../test/matchMedia';
import { TestProviders } from '../../test/providers';
import { sessionExtras } from '../../test/sessionStub';
import { menuCrumbs } from './menuCrumbs';
import { RECENT_STORAGE_KEY } from './recentPages';
import { barItems, itemsOf, MENU_VARIANT_DATA, shownItems, type NewMenuVariant } from './variants';

const VARIANTS = Object.keys(MENU_VARIANT_DATA) as NewMenuVariant[];
const ALL = new Set<string>(PERMISSIONS);

describe('the menu variants', () => {
  it.each(VARIANTS)('%s lists every page of the menu once, each in a group or above them', (id) => {
    const variant = MENU_VARIANT_DATA[id];
    const items = itemsOf(variant, ALL);
    expect(items.map((item) => item.id).sort()).toEqual(MODULES.filter((module) => module.inMenu).map((module) => module.id).sort());
    expect(new Set(items.map((item) => item.path)).size).toBe(items.length);
    for (const item of items) expect(variant.placement[item.id] === 'top' ? item.group === null : item.group !== null, item.id).toBe(true);
    for (const open of variant.defaultOpen) expect([...variant.groups.map((group) => group.id), 'pins', 'recent']).toContain(open);
  });

  it.each(VARIANTS)('%s never lists a page the permission or the mode hides', (id) => {
    const variant = MENU_VARIANT_DATA[id];
    const items = itemsOf(variant, new Set(['dashboard.view']));
    for (const item of items) expect(item.module.permission === null || item.module.permission === 'dashboard.view', item.id).toBe(true);
    const all = itemsOf(variant, ALL);
    expect(shownItems(all, 'simple', null).some((item) => item.advanced)).toBe(false);
    expect(shownItems(all, 'advanced', null)).toHaveLength(all.length);
    // The page that is open stays in the menu.
    const advanced = all.find((item) => item.advanced);
    expect(shownItems(all, 'simple', advanced?.id ?? null)).toContain(advanced);
  });

  it('fills the bar of the phone with the pins of the person, then with the ones of the variant', () => {
    const variant = MENU_VARIANT_DATA.story;
    const visible = shownItems(itemsOf(variant, ALL), 'simple', null);
    expect(barItems(variant, visible, null).map((item) => item.id)).toEqual(['dashboard', 'latest-images', 'image-gallery', 'antenna-alignment']);
    expect(barItems(variant, visible, ['alerts']).map((item) => item.id)).toEqual(['dashboard', 'alerts', 'latest-images', 'image-gallery']);
    expect(barItems(variant, visible, ['no-such-page']).map((item) => item.id)).toHaveLength(4);
  });

  it('puts the group in the trail, and only the two ends on a phone', () => {
    const crumbs = [{ labelKey: 'modules.dashboard', to: '/' }, { labelKey: 'modules.imageGallery' }] as const;
    const story = MENU_VARIANT_DATA.story;
    expect(menuCrumbs(crumbs, story, false).map((crumb) => crumb.labelKey)).toEqual(['menu.labels.dashboard', 'menu.groups.images', 'menu.labels.imageGallery']);
    expect(menuCrumbs(crumbs, story, true).map((crumb) => crumb.labelKey)).toEqual(['menu.labels.dashboard', 'menu.labels.imageGallery']);
  });
});

// ---- the menu on the screen ----

function setViewport(width: number) {
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: width });
  Object.defineProperty(window, 'innerHeight', { configurable: true, value: 900 });
}

function client(menuVariant: NewMenuVariant = 'story'): UiPreferencesClient {
  return {
    getUiPreferences: () =>
      Promise.resolve({ revision: 0, updatedAt: null, preferences: null, defaults: { dashboardStyle: 'widgets-story', dashboardPreset: 'owner', theme: 'light', density: 'style', menuVariant } }),
    saveUiPreferences: () => Promise.resolve({ revision: 1, updatedAt: 'now' }),
  };
}

function Page({ name }: { readonly name: string }) {
  return (
    <>
      <h1>{name}</h1>
      <button type="button">In the page</button>
      <input aria-label="Draft" />
    </>
  );
}

const SCREENS: readonly RouteObject[] = MODULES.map((module) => ({
  path: module.path,
  element: <Page name={module.id} />,
  handle: { page: { titleKey: module.labelKey, crumbs: [{ labelKey: 'modules.dashboard', to: '/' }, ...(module.path === '/' ? [] : [{ labelKey: module.labelKey }])] } },
}));

async function open(path = '/', options: { service?: PreferencesService; variant?: NewMenuVariant; language?: 'en' | 'pt-BR' } = {}) {
  const service = options.service ?? new PreferencesService({ client: client(options.variant) });
  if (options.service === undefined) await service.attach('ana');
  const session: Session = { authenticationActive: true, user: { name: 'ana', role: 'admin' }, ended: false, signIn: vi.fn(), signOut: vi.fn(() => Promise.resolve()), signOutEverywhere: vi.fn(), ...sessionExtras() };
  const router = createMemoryRouter([{ element: <AppLayout />, children: [...SCREENS] }], { initialEntries: [path] });
  const view = render(
    <TestProviders language={options.language ?? 'en'}>
      <PreferencesContext.Provider value={service}>
        <SessionContext.Provider value={session}>
          <RouterProvider router={router} />
        </SessionContext.Provider>
      </PreferencesContext.Provider>
    </TestProviders>,
  );
  return { service, router, session, view };
}

const menu = () => screen.getByRole('navigation', { name: 'Main menu' });
const heading = (name: string) => screen.findByRole('heading', { level: 1, name });

beforeEach(() => {
  window.localStorage.clear();
  // The full interface at its home: in the Simple mode that address opens the Simple mode (ADR-046).
  window.localStorage.setItem('swr.interfaceMode', 'advanced');
  window.history.replaceState(null, '');
  installMatchMedia(false);
  setViewport(1440);
  vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
});

afterEach(() => {
  vi.unstubAllGlobals();
  document.documentElement.removeAttribute('data-theme');
});

describe('the menu on a computer', () => {
  it('has the groups of the mockup, opens and closes them, and remembers it for the person', async () => {
    const { service } = await open();
    expect(within(menu()).getByRole('link', { name: 'Home' })).toHaveAttribute('aria-current', 'page');
    expect(within(menu()).getByRole('button', { name: /^Pinned/ })).toHaveAttribute('aria-expanded', 'false');
    const images = within(menu()).getByRole('button', { name: 'Images' });
    expect(images).toHaveAttribute('aria-expanded', 'true');
    expect(within(menu()).getByRole('link', { name: 'Gallery' })).toHaveAttribute('href', '/image-gallery');
    fireEvent.click(images);
    expect(within(menu()).queryByRole('link', { name: 'Gallery' })).toBeNull();
    expect(service.getSnapshot().document?.menu?.openGroups).toEqual(['reception', 'station']);
  });

  it('pins and unpins a page, and an emptied list of pins stays empty', async () => {
    const { service } = await open();
    fireEvent.click(within(menu()).getByRole('button', { name: 'Pin Alerts' }));
    expect(service.getSnapshot().document?.menu?.pins).toEqual(['latest-images', 'image-gallery', 'alerts']);
    expect(await screen.findByText('Alerts pinned to the top of the menu')).toBeInTheDocument();
    for (const name of ['Latest images', 'Gallery', 'Alerts']) fireEvent.click(within(menu()).getByRole('button', { name: `Pin ${name}` }));
    expect(service.getSnapshot().document?.menu?.pins).toEqual([]);
    expect(within(menu()).queryByRole('button', { name: /^Pinned/ })).toBeNull();
  });

  it('keeps the last pages opened in the browser', async () => {
    const { router } = await open('/image-gallery');
    await act(() => router.navigate('/alerts'));
    await heading('alerts');
    fireEvent.click(within(menu()).getByRole('button', { name: /^Recent/ }));
    expect(JSON.parse(window.localStorage.getItem(RECENT_STORAGE_KEY) ?? '[]')).toEqual(['alerts', 'image-gallery']);
    expect(within(menu()).getAllByRole('link', { name: 'Gallery' })).toHaveLength(2);
  });

  it('changes the mode and says how many screens are hidden', async () => {
    // A screen of the full interface opened by its address in the Simple mode keeps the menu.
    window.localStorage.clear();
    await open('/configuration');
    const mode = screen.getByRole('group', { name: 'Interface mode' });
    expect(within(mode).getByRole('button', { name: 'Simple' })).toHaveAttribute('aria-pressed', 'true');
    expect(screen.getByText(/^\d+ more screens in Advanced$/)).toBeInTheDocument();
    expect(within(menu()).queryByRole('link', { name: 'Receivers' })).toBeNull();
    fireEvent.click(within(mode).getByRole('button', { name: 'Advanced' }));
    expect(within(menu()).getByRole('link', { name: 'Receivers' })).toBeInTheDocument();
    expect(screen.getByText('All screens shown')).toBeInTheDocument();
  });

  it('collapses to icons without starting the page again; the whole menu then opens over the page', async () => {
    const user = userEvent.setup();
    const { service } = await open();
    const draft = await screen.findByLabelText('Draft');
    await user.click(screen.getByRole('button', { name: 'Collapse the menu to icons' }));
    expect(service.getSnapshot().document?.menu?.collapsed).toBe(true);
    const expand = screen.getByRole('button', { name: 'Expand the menu' });
    expect(screen.getByLabelText('Draft')).toBe(draft);
    await user.click(expand);
    const over = screen.getByRole('dialog', { name: 'Main menu' });
    expect(within(over).getByRole('link', { name: 'Home' })).toHaveFocus();
    // Focus goes round inside the menu.
    await user.keyboard('{Shift>}{Tab}{/Shift}');
    expect(over).toContainElement(document.activeElement as HTMLElement);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(expand).toHaveFocus();
  });

  it('opens the account with the version, the language, the theme and both ways to sign out', async () => {
    const user = userEvent.setup();
    const { session } = await open();
    await user.click(screen.getByRole('button', { name: /^ana ?Administrator$/ }));
    const account = screen.getByRole('region', { name: 'Account' });
    expect(within(account).getByText(/Version/)).toBeInTheDocument();
    expect(within(account).getByRole('combobox', { name: 'Language' })).toHaveValue('en');
    expect(within(account).getByRole('button', { name: 'Sign out everywhere' })).toBeInTheDocument();
    await user.click(within(account).getByRole('button', { name: 'Sign out' }));
    expect(session.signOut).toHaveBeenCalledTimes(1);
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('region', { name: 'Account' })).toBeNull();
  });

  it('changes to another menu without starting the page again', async () => {
    const { service } = await open();
    const draft = await screen.findByLabelText('Draft');
    for (const menuVariant of ['analytics', 'mission', 'signal', 'classic', 'story'] as const) {
      act(() => {
        service.update({ menuVariant });
      });
      expect(screen.getByLabelText('Draft'), menuVariant).toBe(draft);
      expect(menu(), menuVariant).toBeInTheDocument();
    }
  });
});

describe('search everything', () => {
  it('opens with Ctrl+K, finds a page by its short and its former name, and opens it with Enter', async () => {
    const user = userEvent.setup();
    const { router } = await open();
    await user.keyboard('{Control>}k{/Control}');
    const input = await screen.findByRole('combobox', { name: 'Search pages, actions and metrics' });
    expect(input).toHaveFocus();
    await user.type(input, 'system mon');
    const option = screen.getByRole('option', { name: /^Computer health/ });
    expect(option).toHaveAttribute('aria-selected', 'true');
    expect(option).toHaveTextContent('Advanced');
    await user.keyboard('{Enter}');
    expect(router.state.location.pathname).toBe('/system-monitor');
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
  });

  it('moves with the arrows, runs an action, and says when nothing is found', async () => {
    const user = userEvent.setup();
    const { service } = await open();
    await user.click(screen.getByRole('button', { name: /^Search everything/ }));
    const input = await screen.findByRole('combobox', { name: 'Search pages, actions and metrics' });
    const first = screen.getAllByRole('option')[0];
    await user.keyboard('{ArrowDown}');
    expect(first).toHaveAttribute('aria-selected', 'false');
    await user.type(input, 'zzzz');
    expect(screen.getByText(/^Nothing found\./)).toHaveAttribute('role', 'status');
    await user.clear(input);
    await user.type(input, 'dark theme');
    await user.keyboard('{Enter}');
    expect(service.getSnapshot().document?.theme).toBe('dark');
    await user.keyboard('{Control>}k{/Control}');
    await screen.findByRole('dialog');
    await user.keyboard('{Control>}k{/Control}');
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
  });

  it('offers nothing of the dashboard in the Simple mode, which has none', async () => {
    window.localStorage.clear();
    await open('/configuration');
    fireEvent.keyDown(document.body, { key: 'k', ctrlKey: true });
    const input = await screen.findByRole('combobox', { name: 'Search pages, actions and metrics' });
    fireEvent.change(input, { target: { value: 'dashboard' } });
    expect(screen.queryByRole('option', { name: /Edit dashboard/ })).toBeNull();
    fireEvent.change(input, { target: { value: 'advanced' } });
    expect(await screen.findByRole('option', { name: /Advanced/ })).toBeInTheDocument();
  });

  it('finds words without their accents in Brazilian Portuguese', async () => {
    const user = userEvent.setup();
    await open('/', { language: 'pt-BR' });
    await user.keyboard('{Control>}k{/Control}');
    await user.type(await screen.findByRole('combobox', { name: 'Buscar páginas, ações e métricas' }), 'saude');
    expect(screen.getByRole('option', { name: /^Saúde do computador/ })).toBeInTheDocument();
  });
});

describe('the menu on a tablet and on a phone', () => {
  it('shows the icons on a tablet; a group opens the menu at that group', async () => {
    setViewport(820);
    const user = userEvent.setup();
    const { router } = await open();
    await user.click(screen.getByRole('button', { name: 'Station: open the menu' }));
    const over = screen.getByRole('dialog', { name: 'Main menu' });
    expect(within(over).getByRole('button', { name: 'Station' })).toHaveFocus();
    expect(document.querySelector('.app-main')).toHaveAttribute('inert');
    await user.click(within(over).getByRole('link', { name: /^Alerts/ }));
    expect(router.state.location.pathname).toBe('/alerts');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(document.querySelector('.app-main')).not.toHaveAttribute('inert');
  });

  it('has the bar on a phone, the sheet behind More and the whole menu', async () => {
    setViewport(390);
    const user = userEvent.setup();
    await open('/image-gallery');
    const bar = screen.getByRole('navigation', { name: 'Quick menu' });
    expect(within(bar).getAllByRole('link').map((link) => link.textContent)).toEqual(['Home', 'Latest', 'Gallery', 'Antenna']);
    expect(within(bar).getByRole('link', { name: 'Gallery' })).toHaveAttribute('aria-current', 'page');
    const more = within(bar).getByRole('button', { name: 'More' });
    await user.click(more);
    const sheet = screen.getByRole('dialog', { name: 'More' });
    expect(within(sheet).getByRole('link', { name: 'Alerts' })).toBeInTheDocument();
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(more).toHaveFocus();
    await user.click(more);
    await user.click(screen.getByRole('button', { name: 'Full menu' }));
    expect(screen.getByRole('dialog', { name: 'Main menu' })).toBeInTheDocument();
  });

  it('closes what is open with the Back of the browser', async () => {
    setViewport(390);
    const user = userEvent.setup();
    await open();
    await user.click(screen.getByRole('button', { name: 'More' }));
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    act(() => {
      window.history.replaceState(null, '');
      window.dispatchEvent(new PopStateEvent('popstate'));
    });
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('accessibility of the menu', () => {
  it.each([
    [1440, 'light'],
    [820, 'dark'],
    [390, 'light'],
  ] as const)('has no violation at %s px in the %s theme, with the menu closed and open', async (width, theme) => {
    setViewport(width);
    const user = userEvent.setup();
    await open('/image-gallery');
    document.documentElement.dataset.theme = theme;
    expect(await accessibilityViolations(document.body)).toEqual([]);
    if (width === 1440) await user.keyboard('{Control>}k{/Control}');
    else await user.click(screen.getByRole('button', { name: width === 820 ? 'Expand the menu' : 'More' }));
    await screen.findByRole('dialog');
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });
});
