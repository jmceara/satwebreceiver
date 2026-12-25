// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useEffect, useRef } from 'react';
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { createMemoryRouter, Link, MemoryRouter, type RouteObject } from 'react-router';
import { RouterProvider } from 'react-router/dom';

import { AppLayout } from '../app/AppLayout';
import { routes } from '../app/routes';
import { accessibilityViolations } from '../test/axe';
import type { RouteHandle } from './pageMeta';
import { PageHeader } from './PageHeader';
import { Shell } from './Shell';
import { TestProviders } from '../test/providers';

let narrow = false;
const listeners = new Set<() => void>();

/** Controllable `matchMedia`: only the drawer query is used by the layout. */
function installMatchMedia() {
  window.matchMedia = ((query: string) => ({
    media: query,
    get matches() {
      return narrow;
    },
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  })) as unknown as typeof window.matchMedia;
}

function setNarrow(value: boolean) {
  narrow = value;
  act(() => {
    listeners.forEach((listener) => {
      listener();
    });
  });
}

beforeEach(() => {
  narrow = false;
  listeners.clear();
  installMatchMedia();
  window.localStorage.clear();
  // The full interface at its home: in the Simple mode that address opens the Simple mode (ADR-046).
  window.localStorage.setItem('swr.interfaceMode', 'advanced');
});

afterEach(() => {
  document.body.classList.remove('drawer-open');
});

function ShellHarness() {
  return (
    <TestProviders>
      <MemoryRouter>
        <Shell
          crumbs={[{ labelKey: 'modules.dashboard' }]}
          menu={<Link to="/other">Menu item</Link>}
          topBarEnd={<span>Status area</span>}
        >
          <PageHeader title="Page" />
        </Shell>
      </MemoryRouter>
    </TestProviders>
  );
}

const PAGE_HANDLE = (titleKey: RouteHandle['page']['titleKey']): RouteHandle => ({
  page: { titleKey, crumbs: [{ labelKey: 'modules.dashboard', to: '/' }, { labelKey: titleKey }] },
});

function renderApp(path = '/') {
  const testRoutes: RouteObject[] = [
    {
      element: <AppLayout />,
      children: [
        { index: true, element: <PageHeader title="Home" />, handle: routes[0]?.children?.[0]?.handle },
        { path: 'other', element: <PageHeader title="Other" />, handle: PAGE_HANDLE('modules.logs') },
      ],
    },
  ];
  const router = createMemoryRouter(testRoutes, { initialEntries: [path] });
  render(
    <TestProviders>
      <RouterProvider router={router} />
    </TestProviders>,
  );
  return router;
}

describe('PageHeader', () => {
  it('renders the title as the h1, with no subtitle or actions by default', () => {
    const { container } = render(<PageHeader title="Receivers" />);
    expect(screen.getByRole('heading', { level: 1, name: 'Receivers' })).toBeInTheDocument();
    expect(container.querySelector('p')).toBeNull();
    expect(container.querySelector('.page-header-actions')).toBeNull();
  });

  it('renders the subtitle and the actions when given', () => {
    render(<PageHeader title="Receivers" subtitle="Connected devices" actions={<button type="button">Add</button>} />);
    expect(screen.getByText('Connected devices')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Add' }).parentElement).toHaveClass('page-header-actions');
  });
});

describe('Shell', () => {
  it('has the landmarks, the menu slot, the free top bar area and the content', () => {
    render(<ShellHarness />);
    expect(screen.getByRole('banner')).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Main menu' })).toContainElement(screen.getByText('Menu item'));
    expect(screen.getByRole('main')).toHaveAttribute('id', 'main-content');
    expect(within(screen.getByRole('banner')).getByText('Status area')).toBeInTheDocument();
    expect(within(screen.getByRole('main')).getByRole('heading', { name: 'Page' })).toBeInTheDocument();
  });

  it('shows the breadcrumb of the page, the last step being the current page', () => {
    render(<ShellHarness />);
    const trail = screen.getByRole('navigation', { name: 'Breadcrumb' });
    expect(within(trail).getByText('Dashboard')).toHaveAttribute('aria-current', 'page');
  });

  it('supports the collapsed menu width', () => {
    const { container } = render(
      <TestProviders>
        <MemoryRouter>
          <Shell crumbs={[]} menuCollapsed>
            <p>Body</p>
          </Shell>
        </MemoryRouter>
      </TestProviders>,
    );
    expect(container.querySelector('.app-shell')).toHaveClass('menu-collapsed');
  });

  it('has the skip link as the first focusable element, and it moves focus to the main region', async () => {
    const user = userEvent.setup();
    renderApp();
    await user.tab();
    const skip = screen.getByRole('link', { name: 'Skip to content' });
    expect(skip).toHaveFocus();
    await user.keyboard('{Enter}');
    expect(screen.getByRole('main')).toHaveFocus();
  });
});

describe('drawer', () => {
  it('is not a drawer above 880 px: no dialog, button collapsed', () => {
    render(<ShellHarness />);
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.queryByRole('button', { name: 'Close menu' })).toBeNull();
  });

  it('opens from the button with aria-expanded and aria-controls, as a modal surface with focus inside', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    render(<ShellHarness />);
    const button = screen.getByRole('button', { name: 'Open menu' });
    expect(button).toHaveAttribute('aria-expanded', 'false');
    await user.click(button);
    const drawer = screen.getByRole('dialog', { name: 'Main menu' });
    expect(drawer).toHaveAttribute('aria-modal', 'true');
    expect(button).toHaveAttribute('aria-expanded', 'true');
    expect(button).toHaveAttribute('aria-controls', drawer.id);
    expect(drawer).toContainElement(document.activeElement as HTMLElement);
    expect(document.body).toHaveClass('drawer-open');
    expect(screen.getByRole('main').closest('.app-main')).toHaveAttribute('inert');
  });

  it('keeps focus inside with Tab and Shift+Tab', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    render(<ShellHarness />);
    await user.click(screen.getByRole('button', { name: 'Open menu' }));
    const drawer = screen.getByRole('dialog');
    for (let i = 0; i < 5; i += 1) {
      await user.tab();
      expect(drawer).toContainElement(document.activeElement as HTMLElement);
    }
    for (let i = 0; i < 5; i += 1) {
      await user.tab({ shift: true });
      expect(drawer).toContainElement(document.activeElement as HTMLElement);
    }
  });

  it('closes with its control and returns focus to the menu button', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    render(<ShellHarness />);
    const button = screen.getByRole('button', { name: 'Open menu' });
    await user.click(button);
    await user.click(screen.getByRole('button', { name: 'Close menu' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(button).toHaveFocus();
    expect(document.body).not.toHaveClass('drawer-open');
  });

  it('closes with Esc', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    render(<ShellHarness />);
    await user.click(screen.getByRole('button', { name: 'Open menu' }));
    await user.keyboard('{Escape}');
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(screen.getByRole('button', { name: 'Open menu' })).toHaveFocus();
  });

  it('closes with a click on the overlay', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    const { container } = render(<ShellHarness />);
    await user.click(screen.getByRole('button', { name: 'Open menu' }));
    await user.click(container.querySelector('.app-overlay') as HTMLElement);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('closes on navigation', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    render(<ShellHarness />);
    await user.click(screen.getByRole('button', { name: 'Open menu' }));
    await user.click(screen.getByRole('link', { name: 'Menu item' }));
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('ends when the screen becomes wide again', async () => {
    setNarrow(true);
    const user = userEvent.setup();
    render(<ShellHarness />);
    await user.click(screen.getByRole('button', { name: 'Open menu' }));
    setNarrow(false);
    expect(screen.queryByRole('dialog')).toBeNull();
    setNarrow(true);
    expect(screen.queryByRole('dialog')).toBeNull();
  });
});

describe('layout route', () => {
  it('sets the document title from the page metadata', () => {
    renderApp();
    expect(document.title).toBe('Dashboard · SatWebReceiver');
  });

  it('follows the page after navigation, moves focus to the main region and updates the breadcrumb', async () => {
    const router = renderApp();
    await act(async () => {
      await router.navigate('/other');
    });
    expect(document.title).toBe('Logs · SatWebReceiver');
    expect(screen.getByRole('main')).toHaveFocus();
    const trail = screen.getByRole('navigation', { name: 'Breadcrumb' });
    expect(within(trail).getByRole('link', { name: 'Dashboard' })).toHaveAttribute('href', '/');
    expect(within(trail).getByText('Logs')).toHaveAttribute('aria-current', 'page');
  });

  it('leaves the focus where a page placed it inside a part that manages its own focus', async () => {
    function Managed() {
      const button = useRef<HTMLButtonElement>(null);
      useEffect(() => {
        button.current?.focus();
      }, []);
      return (
        <div data-manages-focus>
          <button type="button" ref={button}>
            Placed
          </button>
        </div>
      );
    }
    const router = createMemoryRouter(
      [
        {
          element: <AppLayout />,
          children: [
            { index: true, element: <PageHeader title="Home" />, handle: routes[0]?.children?.[0]?.handle },
            { path: 'managed', element: <Managed />, handle: PAGE_HANDLE('modules.logs') },
          ],
        },
      ],
      { initialEntries: ['/'] },
    );
    render(
      <TestProviders>
        <RouterProvider router={router} />
      </TestProviders>,
    );
    await act(async () => {
      await router.navigate('/managed');
    });
    expect(screen.getByRole('button', { name: 'Placed' })).toHaveFocus();
  });

  it('does not steal focus on the first render', () => {
    renderApp();
    expect(screen.getByRole('main')).not.toHaveFocus();
  });

  it('shows the layout text in Brazilian Portuguese', () => {
    window.localStorage.setItem('swr.language', 'pt-BR');
    renderApp();
    expect(screen.getByRole('link', { name: 'Ir para o conteúdo' })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Trilha de navegação' })).toBeInTheDocument();
    expect(screen.getByRole('navigation', { name: 'Menu principal' })).toBeInTheDocument();
  });
});

describe('accessibility', () => {
  it.each([
    ['wide', false],
    ['narrow', true],
  ])('has no violations in both themes at %s width', async (_name, isNarrow) => {
    document.title = 'SatWebReceiver';
    for (const theme of ['light', 'dark']) {
      document.documentElement.dataset.theme = theme;
      setNarrow(isNarrow);
      const { unmount } = render(<ShellHarness />);
      expect(await accessibilityViolations(document.documentElement), `${theme} closed`).toEqual([]);
      if (isNarrow) {
        await userEvent.setup().click(screen.getByRole('button', { name: 'Open menu' }));
        expect(await accessibilityViolations(document.documentElement), `${theme} open`).toEqual([]);
      }
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
