// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { PERMISSIONS } from './permissions';
import { ApiClientError } from '../api/errors';
import type { AuthSession } from '../api/types';
import { accessibilityViolations } from '../test/axe';
import { installMatchMedia } from '../test/matchMedia';
import { fakeSocketClient, TestProviders } from '../test/providers';
import { Providers } from './Providers';
import { routes } from './routes';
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
    return rest(url);
  });
  vi.stubGlobal('fetch', fetchMock);
  return fetchMock;
}

const requestedPaths = (fetchMock: ReturnType<typeof backend>) => fetchMock.mock.calls.map(([input]) => input as string);

/** The whole application: providers, session state, router and shell. */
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
  // A stored language: the interface does not ask the server for the configured one.
  window.localStorage.setItem('swr.language', 'en');
  installMatchMedia(false);
});

afterEach(() => {
  vi.unstubAllGlobals();
});

describe('the session gate', () => {
  it('shows the interface as before while authentication is not active, with no account item', async () => {
    const fetchMock = backend({ authenticationActive: false, user: null, permissions: [...PERMISSIONS] });
    const { connect } = renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(connect).toHaveBeenCalled();
    expect(screen.queryByRole('button', { name: 'Sign out' })).toBeNull();
    expect(requestedPaths(fetchMock)[0]).toBe('/api/v1/auth/session');
  });

  it('shows only the sign-in screen while authentication is active and nobody is signed in', async () => {
    const fetchMock = backend({ authenticationActive: true, user: null, permissions: [] });
    const { connect } = renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' })).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Main menu' })).toBeNull();
    // Nothing but the session was asked, and the WebSocket was not opened.
    expect(requestedPaths(fetchMock)).toEqual(['/api/v1/auth/session']);
    expect(connect).not.toHaveBeenCalled();
  });

  it('opens the interface after sign-in, with the account in the menu footer', async () => {
    backend({ authenticationActive: true, user: null, permissions: [] });
    const user = userEvent.setup();
    const { connect } = renderApplication();
    await user.type(await screen.findByLabelText(/^User name/), 'ana');
    await user.type(screen.getByLabelText(/^Password/), 'correct horse battery{Enter}');
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(connect).toHaveBeenCalled();
    const account = screen.getByRole('group', { name: 'Account' });
    expect(within(account).getByText('ana')).toBeInTheDocument();
    expect(within(account).getByText('Operator')).toBeInTheDocument();
  });

  it('opens the interface at once for a session that is still valid', async () => {
    backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] });
    renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(within(screen.getByRole('group', { name: 'Account' })).getByText('Administrator')).toBeInTheDocument();
  });

  it('returns to the sign-in screen when a request answers that there is no session', async () => {
    const fetchMock = backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] }, () =>
      Promise.resolve(json(401, NOT_AUTHENTICATED)),
    );
    renderApplication();
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' })).toBeInTheDocument();
    expect(screen.getByText('Your session ended. Sign in again to continue.')).toBeInTheDocument();
    expect(screen.queryByRole('navigation', { name: 'Main menu' })).toBeNull();
    // A module of the interface asked, and was refused.
    expect(requestedPaths(fetchMock).length).toBeGreaterThan(1);
  });

  it('signs out from the menu footer and shows the sign-in screen', async () => {
    const fetchMock = backend({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] });
    const user = userEvent.setup();
    renderApplication();
    await user.click(await screen.findByRole('button', { name: 'Sign out' }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' })).toBeInTheDocument();
    expect(requestedPaths(fetchMock)).toContain('/api/v1/auth/sign-out');
    // A sign-out chosen by the user is not an ended session.
    expect(screen.queryByText('Your session ended. Sign in again to continue.')).toBeNull();
  });

  it('says so when the session cannot be read, and tries again on request', async () => {
    const getSession = vi
      .fn<SessionClient['getSession']>()
      .mockRejectedValueOnce(
        new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'unreachable', status: null }),
      )
      .mockResolvedValueOnce({ authenticationActive: false, user: null, permissions: [...PERMISSIONS] });
    const client: SessionClient = { getSession, signIn: vi.fn(), signOut: vi.fn() };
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
    renderShell({ authenticationActive: true, user: { name: 'ana', role: 'viewer' }, ended: false, signIn: vi.fn(), signOut });
    expect(screen.getByText('Viewer')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Sign out' }));
    expect(signOut).toHaveBeenCalledTimes(1);
    await waitFor(() => {
      expect(screen.getByText(/Could not sign out\./)).toBeInTheDocument();
    });
    expect(screen.getByRole('button', { name: 'Sign out' })).toBeEnabled();
  });

  it('has no automated accessibility violations in both themes', async () => {
    const session: Session = { authenticationActive: true, user: { name: 'ana', role: 'operator' }, ended: false, signIn: vi.fn(), signOut: vi.fn() };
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
          value={{ authenticationActive: true, user: { name: 'ana', role: 'admin' }, ended: false, signIn: vi.fn(), signOut: vi.fn() }}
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
