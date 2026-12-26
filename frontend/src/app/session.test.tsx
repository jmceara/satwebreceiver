// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { PERMISSIONS } from './permissions';
import { ApiClientError } from '../api/errors';
import { reportSessionEnded } from '../api/sessionEvents';
import type { AuthSession } from '../api/types';
import { accessibilityViolations } from '../test/axe';
import { installMatchMedia } from '../test/matchMedia';
import { fakeSocketClient, TestProviders } from '../test/providers';
import { Providers } from './Providers';
import { routes } from './routes';
import { clientExtras, sessionExtras } from '../test/sessionStub';
import { SessionContext, type Session, type SessionClient } from './session';
import { SessionProvider } from './SessionProvider';

function json(status: number, body: unknown): Response {
  return new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

const NOT_AUTHENTICATED = {
  error: { code: 'auth.not_authenticated', class: 'not_authenticated', message: 'Sign in first.', requestId: 'req-9' },
};

/**
 * The backend, simulated at the `fetch` level so the shared client and its report of an ended session
 * are the real ones. `rest` answers every request other than the session resources.
 */
function backend(session: AuthSession, rest: (url: string) => Promise<Response> = () => new Promise<Response>(() => undefined)) {
  const fetchMock = vi.fn<typeof fetch>((input) => {
    const url = input as string;
    if (url === '/api/v1/auth/session') return Promise.resolve(json(200, session));
    if (url === '/api/v1/auth/sign-in') return Promise.resolve(json(200, { user: { name: 'ana', role: 'operator' }, permissions: ['dashboard.view'] }));
    if (url === '/api/v1/auth/sign-out') return Promise.resolve(new Response(null, { status: 204 }));
    // No public page: the address of the station shows the sign-in screen.
    if (url === '/api/v1/public/gallery') return Promise.resolve(json(404, { error: { code: 'public.not_found', message: 'x' } }));
    if (url === '/api/v1/auth/sign-out-everywhere') return Promise.resolve(new Response(null, { status: 204 }));
    return rest(url);
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

const requestedPaths = (fetchMock: ReturnType<typeof backend>) => fetchMock.mock.calls.map(([input]) => input as string);

/** The whole application: providers, session state, router and shell. */
/**
 * How long a test waits for the first screen of the whole application. The default of one second is too short when the
 * first test of this file renders the application while every other test file runs in parallel (the modules are not
 * warm yet): it failed that way in full runs and passed alone.
 */
const FIRST_SCREEN = { timeout: 5_000 };

function renderApplication() {
  const socket = fakeSocketClient('closed');
  const connect = vi.spyOn(socket, 'connect');
  render(
    <Providers socketClient={socket}>
      <RouterProvider router={createMemoryRouter(routes)} />
    </Providers>,
  );
  return { connect };
}

beforeEach(() => {
  window.localStorage.clear();
  // The full interface at its home: in the Simple mode that address opens the Simple mode (ADR-046).
  window.localStorage.setItem('swr.interfaceMode', 'advanced');
  // A stored language: the interface does not ask the server for the configured one.
  window.localStorage.setItem('swr.language', 'en');
  installMatchMedia(false);
  // A computer: the account is at the foot of the menu.
  Object.defineProperty(window, 'innerWidth', { configurable: true, value: 1440 });
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the session gate', () => {
  it('shows the interface as before while authentication is not active, with no account item', async () => {
    const fetchMock = backend({ authenticationActive: false, user: null, permissions: [...PERMISSIONS] });
    const { connect } = renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' }, FIRST_SCREEN)).toBeInTheDocument();
    // The connection starts in an effect that runs after the screen is committed: wait for it.
    await waitFor(() => {
      expect(connect).toHaveBeenCalled();
    });
    expect(screen.queryByRole('button', { name: 'Sign out' })).toBeNull();
    expect(requestedPaths(fetchMock)[0]).toBe('/api/v1/auth/session');
  });

  it('shows only the sign-in screen while authentication is active and nobody is signed in', async () => {
    const fetchMock = backend({ authenticationActive: true, user: null, permissions: [] });
    const { connect } = renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' }, FIRST_SCREEN)).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Main menu' })).toBeNull();
    // Nothing but the session and the public station defaults of the interface (the theme of this screen) were asked,
    // and the WebSocket was not opened.
    expect(requestedPaths(fetchMock).sort()).toEqual(['/api/v1/auth/session', '/api/v1/preferences/ui', '/api/v1/public/gallery']);
    expect(connect).not.toHaveBeenCalled();
  });

  it('opens the interface after sign-in, with the account in the menu footer', async () => {
    backend({ authenticationActive: true, user: null, permissions: [] });
    const user = userEvent.setup();
    const { connect } = renderApplication();
    await user.type(await screen.findByLabelText(/^User name/), 'ana');
    await user.type(screen.getByLabelText(/^Password/), 'correct horse battery{Enter}');
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' }, FIRST_SCREEN)).toBeInTheDocument();
    // The connection starts in an effect that runs after the screen is committed: wait for it.
    await waitFor(() => {
      expect(connect).toHaveBeenCalled();
    });
    const account = screen.getByRole('button', { name: /^ana/ });
    expect(within(account).getByText('ana')).toBeInTheDocument();
    expect(within(account).getByText('Operator')).toBeInTheDocument();
  });

  it('opens the interface at once for a session that is still valid', async () => {
    backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] });
    renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' }, FIRST_SCREEN)).toBeInTheDocument();
    expect(screen.getByRole('button', { name: /^ana ?Administrator$/ })).toBeInTheDocument();
  });

  it('returns to the sign-in screen when a request answers that there is no session', async () => {
    const fetchMock = backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] }, () =>
      Promise.resolve(json(401, NOT_AUTHENTICATED)),
    );
    renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' }, FIRST_SCREEN)).toBeInTheDocument();
    expect(screen.getByText('Your session ended. Sign in again to continue where you were; changes not yet saved on the page are kept.')).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Main menu' })).toBeNull();
    // A module of the interface asked, and was refused.
    expect(requestedPaths(fetchMock).length).toBeGreaterThan(1);
  });

  it('signs out from the menu footer and shows the sign-in screen', async () => {
    const fetchMock = backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] });
    const user = userEvent.setup();
    renderApplication();
    await user.click(await screen.findByRole('button', { name: /^ana ?Administrator$/ }, FIRST_SCREEN));
    await user.click(await screen.findByRole('button', { name: 'Sign out' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' }, FIRST_SCREEN)).toBeInTheDocument();
    expect(requestedPaths(fetchMock)).toContain('/api/v1/auth/sign-out');
    // A sign-out chosen by the user is not an ended session.
    expect(screen.queryByText('Your session ended. Sign in again to continue where you were; changes not yet saved on the page are kept.')).toBeNull();
  });

  it('says so when the session cannot be read, and tries again on request', async () => {
    const getSession = vi
      .fn<SessionClient['getSession']>()
      .mockRejectedValueOnce(
        new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'unreachable', status: null }),
      )
      .mockResolvedValueOnce({ authenticationActive: false, user: null, permissions: [...PERMISSIONS] });
    const client: SessionClient = { getSession, signIn: vi.fn(), signOut: vi.fn(), signOutEverywhere: vi.fn(), ...clientExtras() };
    const user = userEvent.setup();
    render(
      <TestProviders language="en">
        <SessionProvider client={client}>
          <p>Interface</p>
        </SessionProvider>
      </TestProviders>,
    );
    expect(await screen.findByText(/The application could not be reached/)).toBeInTheDocument();
    expect(screen.queryByText('Interface')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Try again' }));
    expect(await screen.findByText('Interface')).toBeInTheDocument();
  });
});

describe('a station whose accounts cannot be read (task 451)', () => {
  it('shows the reason instead of the interface or the sign-in, in the language of the reader', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'api.accounts_unavailable',
      message: 'Refused.',
      status: 503,
      errorClass: 'temporarily_unavailable',
      requestId: 'req-451',
    });
    const getSession = vi.fn<SessionClient['getSession']>().mockRejectedValue(refused);
    const client: SessionClient = { getSession, signIn: vi.fn(), signOut: vi.fn(), signOutEverywhere: vi.fn(), ...clientExtras() };
    render(
      <TestProviders language="pt-BR">
        <SessionProvider client={client}>
          <p>Interface</p>
        </SessionProvider>
      </TestProviders>,
    );
    expect(await screen.findByText(/As contas da estação não puderam ser lidas/)).toBeInTheDocument();
    expect(screen.queryByText('Interface')).toBeNull();
    expect(screen.queryByRole('textbox')).toBeNull();
  });
});

describe('a session that ended while the page was open (task 118)', () => {
  function Draft() {
    return (
      <label>
        Draft
        <input type="text" />
      </label>
    );
  }

  function renderKept(signedInAs: string) {
    const client: SessionClient = {
      getSession: vi.fn<SessionClient['getSession']>().mockResolvedValue({
        authenticationActive: true,
        user: { name: 'ana', role: 'operator' },
        permissions: ['dashboard.view'],
      }),
      signIn: vi.fn<SessionClient['signIn']>().mockResolvedValue({ user: { name: signedInAs, role: 'operator' }, permissions: ['dashboard.view'] }),
      signOut: vi.fn(),
      signOutEverywhere: vi.fn(),
      ...clientExtras(),
    };
    render(
      <TestProviders language="en">
        <SessionProvider client={client}>
          <Draft />
        </SessionProvider>
      </TestProviders>,
    );
    return client;
  }

  async function endAndSignIn(user: ReturnType<typeof userEvent.setup>) {
    await user.type(await screen.findByLabelText('Draft'), 'unsaved text');
    act(() => {
      reportSessionEnded();
    });
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' }, FIRST_SCREEN)).toBeInTheDocument();
    expect(screen.getByText(/Your session ended\. Sign in again to continue where you were/)).toBeInTheDocument();
    // The page is kept but hidden: nobody can read or use it without a session.
    expect(screen.queryByRole('textbox', { name: 'Draft' })).toBeNull();
    expect(document.querySelector('.session-page[hidden][inert]')).not.toBeNull();
    await user.type(screen.getByLabelText(/^User name/), 'ana');
    await user.type(screen.getByLabelText(/^Password/), 'a long password');
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
  }

  it('gives the same user the page back with its unsaved changes', async () => {
    const user = userEvent.setup();
    renderKept('ana');
    await endAndSignIn(user);
    expect(await screen.findByLabelText('Draft')).toHaveValue('unsaved text');
  });

  it('starts the page afresh for another user', async () => {
    const user = userEvent.setup();
    renderKept('bruno');
    await endAndSignIn(user);
    expect(await screen.findByLabelText('Draft')).toHaveValue('');
  });

  it('does not keep the page after a sign-out chosen by the user', async () => {
    const user = userEvent.setup();
    const fetchMock = backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] });
    renderApplication();
    await user.click(await screen.findByRole('button', { name: /^ana ?Administrator$/ }, FIRST_SCREEN));
    await user.click(await screen.findByRole('button', { name: 'Sign out everywhere' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' }, FIRST_SCREEN)).toBeInTheDocument();
    expect(requestedPaths(fetchMock)).toContain('/api/v1/auth/sign-out-everywhere');
    expect(screen.queryByText(/Your session ended/)).toBeNull();
    expect(document.querySelector('.session-page')).toBeNull();
  });

  it('says it in Brazilian Portuguese', async () => {
    const client: SessionClient = {
      getSession: vi.fn<SessionClient['getSession']>().mockResolvedValue({ authenticationActive: true, user: { name: 'ana', role: 'viewer' }, permissions: [] }),
      signIn: vi.fn(),
      signOut: vi.fn(),
      signOutEverywhere: vi.fn(),
      ...clientExtras(),
    };
    render(
      <TestProviders language="pt-BR">
        <SessionProvider client={client}>
          <p>Interface</p>
        </SessionProvider>
      </TestProviders>,
    );
    await screen.findByText('Interface');
    act(() => {
      reportSessionEnded();
    });
    expect(await screen.findByText(/Sua sessão terminou\. Entre novamente para continuar de onde parou/)).toBeInTheDocument();
  });
});

describe('the account item', () => {
  function renderShell(session: Session) {
    return render(
      <TestProviders language="en">
        <SessionContext.Provider value={session}>
          <RouterProvider router={createMemoryRouter(routes)} />
        </SessionContext.Provider>
      </TestProviders>,
    );
  }

  beforeEach(() => {
    vi.stubGlobal('fetch', () => new Promise<Response>(() => undefined));
  });

  it('is absent without a provider or without a user', () => {
    render(
      <TestProviders language="en">
        <RouterProvider router={createMemoryRouter(routes)} />
      </TestProviders>,
    );
    expect(screen.queryByRole('group', { name: 'Account' })).toBeNull();
  });

  it('shows a failed sign-out as a toast and keeps the interface', async () => {
    const signOut = vi.fn<Session['signOut']>(() =>
      Promise.reject(new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'x', status: null })),
    );
    const user = userEvent.setup();
    renderShell({ authenticationActive: true, user: { name: 'ana', role: 'viewer' }, ended: false, signIn: vi.fn(), signOut, signOutEverywhere: vi.fn(), ...sessionExtras() });
    expect(screen.getByText('Viewer')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
    expect(signOut).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByText(/Could not sign out\./)).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: 'Sign out' })).toBeEnabled();
  });

  it('has no automated accessibility violations in both themes', async () => {
    const session: Session = { authenticationActive: true, user: { name: 'ana', role: 'operator' }, ended: false, signIn: vi.fn(), signOut: vi.fn(), signOutEverywhere: vi.fn(), ...sessionExtras() };
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const { unmount } = renderShell(session);
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });

  it('speaks Brazilian Portuguese', () => {
    render(
      <TestProviders language="pt-BR">
        <SessionContext.Provider
          value={{ authenticationActive: true, user: { name: 'ana', role: 'admin' }, ended: false, signIn: vi.fn(), signOut: vi.fn(), signOutEverywhere: vi.fn(), ...sessionExtras() }}
        >
          <RouterProvider router={createMemoryRouter(routes)} />
        </SessionContext.Provider>
      </TestProviders>,
    );
    const account = screen.getByRole('group', { name: 'Conta' });
    expect(within(account).getByText('Administrador')).toBeInTheDocument();
    expect(within(account).getByRole('button', { name: 'Sair' })).toBeInTheDocument();
  });
});
