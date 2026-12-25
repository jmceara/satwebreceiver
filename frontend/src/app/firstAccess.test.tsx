// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { createMemoryRouter } from 'react-router';
import { RouterProvider } from 'react-router/dom';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../api/errors';
import { isAuthSession } from '../api/guards';
import type { AuthSession, SignedIn } from '../api/types';
import { AccountPage } from '../modules/account/AccountPage';
import { accessibilityViolations } from '../test/axe';
import { TestProviders } from '../test/providers';
import { validateNewPassword } from './ChangePasswordForm';
import { PERMISSIONS } from './permissions';
import { routes } from './routes';
import { SessionContext, type Session, type SessionClient } from './session';
import { SessionProvider } from './SessionProvider';

const GOOD = 'a long enough password';
const NEW = 'another long password';

function apiError(status: number, code: string, errorClass: string, fields: ApiClientError['fields'] = []) {
  return new ApiClientError({ kind: 'api', code, message: 'Refused.', status, errorClass, requestId: 'req-5', fields });
}

function client(session: AuthSession, overrides: Partial<SessionClient> = {}) {
  return {
    getSession: vi.fn<SessionClient['getSession']>(() => Promise.resolve(session)),
    signIn: vi.fn<SessionClient['signIn']>(() => Promise.reject(new Error('not used'))),
    signOut: vi.fn<SessionClient['signOut']>(() => Promise.resolve(null)),
    signOutEverywhere: vi.fn<SessionClient['signOutEverywhere']>(() => Promise.resolve(null)),
    setupAdministrator: vi.fn<SessionClient['setupAdministrator']>(() =>
      Promise.resolve({ user: { name: 'owner', role: 'admin' }, permissions: [...PERMISSIONS] } satisfies SignedIn),
    ),
    changePassword: vi.fn<SessionClient['changePassword']>(() => Promise.resolve(null)),
    ...overrides,
  };
}

beforeEach(() => {
  window.localStorage.clear();
  // The full interface at its home: in the Simple mode that address opens the Simple mode (ADR-046).
  window.localStorage.setItem('swr.interfaceMode', 'advanced');
});

describe('the new-password checks', () => {
  it('follow the rules of the server and need both entries to agree', () => {
    expect(validateNewPassword('ana', '', '')).toEqual({ next: 'password.required' });
    expect(validateNewPassword('ana', 'short', 'short')).toEqual({ next: 'password.tooShort' });
    expect(validateNewPassword('ana', 'x'.repeat(129), 'x'.repeat(129))).toEqual({ next: 'password.tooLong' });
    expect(validateNewPassword('a'.repeat(12), 'A'.repeat(12), 'A'.repeat(12))).toEqual({ next: 'password.sameAsUserName' });
    expect(validateNewPassword('ana', GOOD, `${GOOD}x`)).toEqual({ confirm: 'password.mismatch' });
    expect(validateNewPassword('ana', GOOD, GOOD)).toEqual({});
    // Characters outside the basic plane count once, as the server counts them.
    expect(validateNewPassword('ana', '🔑'.repeat(12), '🔑'.repeat(12))).toEqual({});
  });
});

describe('the session answer of the first access', () => {
  it('accepts the setup state and refuses a malformed one', () => {
    const base = { authenticationActive: false, user: null, permissions: [] };
    expect(isAuthSession({ ...base, setup: { open: true, codeRequired: true } })).toBe(true);
    expect(isAuthSession(base)).toBe(true);
    expect(isAuthSession({ ...base, setup: { open: true } })).toBe(false);
    expect(isAuthSession({ authenticationActive: true, user: { name: 'ana', role: 'admin', mustChangePassword: true }, permissions: [] })).toBe(true);
    expect(isAuthSession({ authenticationActive: true, user: { name: 'ana', role: 'admin', mustChangePassword: 'yes' }, permissions: [] })).toBe(false);
  });
});

describe('the notice while no administrator exists', () => {
  function renderApp(session: AuthSession, path = '/') {
    const fake = client(session);
    render(
      <TestProviders language="en">
        <SessionProvider client={fake}>
          <RouterProvider router={createMemoryRouter(routes, { initialEntries: [path] })} />
        </SessionProvider>
      </TestProviders>,
    );
    return fake;
  }

  it('is shown on every page, with the way to the first administrator, and the interface stays usable', async () => {
    renderApp({ authenticationActive: false, user: null, permissions: [...PERMISSIONS], setup: { open: true, codeRequired: false } });
    expect(await screen.findByText('No administrator exists yet')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Create the administrator' })).toHaveAttribute('href', '/administration');
    expect(screen.getByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
  });

  it('is not shown once an administrator exists', async () => {
    renderApp({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] });
    expect(await screen.findByRole('heading', { level: 1, name: 'Dashboard' })).toBeInTheDocument();
    expect(screen.queryByText('No administrator exists yet')).toBeNull();
  });

  it('creates the administrator from the Administration page and signs it in', async () => {
    const fake = renderApp(
      { authenticationActive: false, user: null, permissions: [...PERMISSIONS], setup: { open: true, codeRequired: true } },
      '/administration',
    );
    const events = userEvent.setup();
    await events.type(await screen.findByLabelText(/^Setup code/), 'ABCDE-FGHIJ-KLMNO-PQRST-UVWXY');
    await events.type(screen.getByLabelText(/^User name/), 'owner');
    await events.type(screen.getByLabelText(/^Password/), GOOD);
    await events.type(screen.getByLabelText(/^Repeat the password/), GOOD);
    await events.click(screen.getByRole('button', { name: 'Create the administrator' }));
    await waitFor(() => {
      expect(fake.setupAdministrator).toHaveBeenCalledWith({
        userName: 'owner',
        password: GOOD,
        setupCode: 'ABCDE-FGHIJ-KLMNO-PQRST-UVWXY',
      });
    });
    // The notice goes away and the account of the new administrator is in the menu.
    await waitFor(() => {
      expect(screen.queryByText('No administrator exists yet')).toBeNull();
    });
    expect(screen.getByRole('group', { name: 'Account' })).toHaveTextContent('owner');
  });
});

describe('the forced password change', () => {
  const FORCED: AuthSession = {
    authenticationActive: true,
    user: { name: 'bia', role: 'operator', mustChangePassword: true },
    permissions: ['dashboard.view'],
  };

  function renderForced(fake = client(FORCED), language: 'en' | 'pt-BR' = 'en') {
    render(
      <TestProviders language={language}>
        <SessionProvider client={fake}>
          <p>Interface</p>
        </SessionProvider>
      </TestProviders>,
    );
    return fake;
  }

  it('shows the change instead of the interface, and the interface after the change', async () => {
    const fake = renderForced();
    const events = userEvent.setup();
    expect(await screen.findByRole('heading', { level: 1, name: 'Choose a new password' })).toBeInTheDocument();
    expect(screen.queryByText('Interface')).toBeNull();
    expect(screen.getByText(/An administrator set the password of bia/)).toBeInTheDocument();
    await events.type(screen.getByLabelText(/^Current password/), GOOD);
    await events.type(screen.getByLabelText(/^New password/), NEW);
    await events.type(screen.getByLabelText(/^Repeat the password/), NEW);
    await events.click(screen.getByRole('button', { name: 'Change password' }));
    await waitFor(() => {
      expect(fake.changePassword).toHaveBeenCalledWith({ currentPassword: GOOD, newPassword: NEW });
    });
    expect(await screen.findByText('Interface')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Choose a new password' })).toBeNull();
  });

  it('checks the entries before asking the server and shows what is wrong at its field', async () => {
    const fake = renderForced();
    const events = userEvent.setup();
    await screen.findByRole('heading', { level: 1, name: 'Choose a new password' });
    await events.click(screen.getByRole('button', { name: 'Change password' }));
    expect(screen.getByText('Enter your current password.')).toBeInTheDocument();
    expect(screen.getByText('Enter a password.')).toBeInTheDocument();
    await events.type(screen.getByLabelText(/^Current password/), GOOD);
    await events.type(screen.getByLabelText(/^New password/), NEW);
    await events.type(screen.getByLabelText(/^Repeat the password/), 'different');
    await events.click(screen.getByRole('button', { name: 'Change password' }));
    expect(screen.getByText('The two passwords are not the same.')).toBeInTheDocument();
    expect(fake.changePassword).not.toHaveBeenCalled();
  });

  it('says the current password is wrong at its field and clears it', async () => {
    const fake = renderForced(
      client(FORCED, {
        changePassword: vi.fn(() =>
          Promise.reject(
            apiError(400, 'auth.invalid_request', 'invalid_input', [
              { field: 'currentPassword', code: 'auth.current_password_incorrect', message: 'no' },
            ]),
          ),
        ),
      }),
    );
    const events = userEvent.setup();
    await screen.findByRole('heading', { level: 1, name: 'Choose a new password' });
    await events.type(screen.getByLabelText(/^Current password/), 'wrong password 1');
    await events.type(screen.getByLabelText(/^New password/), NEW);
    await events.type(screen.getByLabelText(/^Repeat the password/), NEW);
    await events.click(screen.getByRole('button', { name: 'Change password' }));
    expect(await screen.findByText('The current password is not correct.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^Current password/)).toHaveValue('');
    expect(fake.changePassword).toHaveBeenCalledTimes(1);
  });

  it('lets the user sign out instead', async () => {
    const fake = renderForced();
    const events = userEvent.setup();
    await events.click(await screen.findByRole('button', { name: 'Sign out' }));
    await waitFor(() => {
      expect(fake.signOut).toHaveBeenCalledTimes(1);
    });
    expect(await screen.findByRole('heading', { level: 1, name: 'Sign in' })).toBeInTheDocument();
  });

  it('speaks Brazilian Portuguese and has no accessibility violations in both themes', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const { unmount } = render(
        <TestProviders language="pt-BR">
          <SessionProvider client={client(FORCED)}>
            <p>Interface</p>
          </SessionProvider>
        </TestProviders>,
      );
      expect(await screen.findByRole('heading', { level: 1, name: 'Escolha uma nova senha' })).toBeInTheDocument();
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});

describe('the Account page', () => {
  function sessionOf(partial: Partial<Session>): Session {
    return {
      authenticationActive: true,
      user: { name: 'ana', role: 'operator' },
      ended: false,
      setup: null,
      setupAdministrator: vi.fn(() => Promise.resolve()),
      changePassword: vi.fn(() => Promise.resolve()),
      signIn: vi.fn(() => Promise.resolve()),
      signOut: vi.fn(() => Promise.resolve()),
      signOutEverywhere: vi.fn(() => Promise.resolve()),
      ...partial,
    };
  }

  function renderAccount(value: Session, language: 'en' | 'pt-BR' = 'en') {
    render(
      <TestProviders language={language}>
        <SessionContext.Provider value={value}>
          <RouterProvider router={createMemoryRouter([{ path: '/account', element: <AccountPage /> }], { initialEntries: ['/account'] })} />
        </SessionContext.Provider>
      </TestProviders>,
    );
  }

  it('shows who is signed in and changes the password, telling the result', async () => {
    const value = sessionOf({});
    renderAccount(value);
    const events = userEvent.setup();
    expect(screen.getByRole('heading', { level: 1, name: 'Account' })).toBeInTheDocument();
    expect(screen.getByText('ana')).toBeInTheDocument();
    expect(screen.getByText('Operator')).toBeInTheDocument();
    await events.type(screen.getByLabelText(/^Current password/), GOOD);
    await events.type(screen.getByLabelText(/^New password/), NEW);
    await events.type(screen.getByLabelText(/^Repeat the password/), NEW);
    await events.click(screen.getByRole('button', { name: 'Change password' }));
    await waitFor(() => {
      expect(value.changePassword).toHaveBeenCalledWith({ currentPassword: GOOD, newPassword: NEW });
    });
    expect(await screen.findByText('Your password was changed.')).toBeInTheDocument();
    expect(screen.getByLabelText(/^New password/)).toHaveValue('');
  });

  it.each([
    ['Sign out', 'signOut'],
    ['Sign out everywhere', 'signOutEverywhere'],
  ] as const)('%s ends the session on the server', async (label, member) => {
    const value = sessionOf({});
    renderAccount(value);
    await userEvent.setup().click(screen.getByRole('button', { name: label }));
    expect(value[member]).toHaveBeenCalledTimes(1);
  });

  it('says there is no account while authentication is not active, and points to the first access', () => {
    renderAccount(sessionOf({ authenticationActive: false, user: null, setup: { open: true, codeRequired: false } }));
    expect(screen.getByText('No account in use')).toBeInTheDocument();
    expect(screen.getByRole('link', { name: 'Create the administrator' })).toHaveAttribute('href', '/administration');
    expect(screen.queryByLabelText(/^Current password/)).toBeNull();
  });

  it('speaks Brazilian Portuguese', () => {
    renderAccount(sessionOf({}), 'pt-BR');
    expect(screen.getByRole('heading', { level: 1, name: 'Conta' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Alterar senha' })).toBeInTheDocument();
  });
});

describe('the account item of the menu', () => {
  it('opens the Account page and the Administration entry is in the menu of administrators only', async () => {
    const admin: AuthSession = { authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] };
    const events = userEvent.setup();
    const fake = client(admin);
    render(
      <TestProviders language="en">
        <SessionProvider client={fake}>
          <RouterProvider router={createMemoryRouter(routes, { initialEntries: ['/'] })} />
        </SessionProvider>
      </TestProviders>,
    );
    const menu = await screen.findByRole('navigation', { name: 'Main menu' });
    await events.click(within(menu).getByRole('button', { name: 'System' }));
    expect(within(menu).getByRole('link', { name: 'Administration' })).toBeInTheDocument();
    await events.click(within(menu).getByRole('link', { name: /ana/ }));
    expect(await screen.findByRole('heading', { level: 1, name: 'Account' })).toBeInTheDocument();
  });

  it('leaves the Administration entry out of the menu of an operator and says no permission at its address', async () => {
    const operator: AuthSession = {
      authenticationActive: true,
      user: { name: 'bia', role: 'operator' },
      permissions: PERMISSIONS.filter((p) => p !== 'administration.view' && p !== 'users.manage'),
    };
    render(
      <TestProviders language="en">
        <SessionProvider client={client(operator)}>
          <RouterProvider router={createMemoryRouter(routes, { initialEntries: ['/administration'] })} />
        </SessionProvider>
      </TestProviders>,
    );
    expect(await screen.findByText('No permission')).toBeInTheDocument();
    expect(screen.queryByRole('link', { name: 'Administration' })).toBeNull();
  });
});
