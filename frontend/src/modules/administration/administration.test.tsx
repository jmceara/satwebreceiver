// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isRevokedSessions, isSessionList, isUserCreated, isUserList } from '../../api/guards';
import type { SessionList, SessionSummary, UserList, UserSummary } from '../../api/types';
import { SessionContext, type Session } from '../../app/session';
import type { Language } from '../../i18n/language';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { AdministrationPage, type AdministrationApi } from './AdministrationPage';

const GOOD = 'a long enough password';

function user(partial: Partial<UserSummary> & Pick<UserSummary, 'id' | 'name'>): UserSummary {
  return {
    role: 'viewer',
    enabled: true,
    createdAt: '2026-11-01T10:00:00.000Z',
    lastSignInAt: null,
    mustChangePassword: false,
    sessions: 0,
    ...partial,
  };
}

const USERS: UserList = {
  users: [
    user({ id: 1, name: 'ana', role: 'admin', lastSignInAt: '2026-11-20T08:30:00.000Z', sessions: 2 }),
    user({ id: 2, name: 'bia', role: 'operator', sessions: 1 }),
    user({ id: 3, name: 'caio', enabled: false, mustChangePassword: true }),
  ],
  roles: ['viewer', 'operator', 'admin'],
};

function session(partial: Partial<SessionSummary> & Pick<SessionSummary, 'id' | 'userName'>): SessionSummary {
  return {
    userId: 1,
    createdAt: '2026-11-20T08:00:00.000Z',
    lastUsedAt: '2026-11-20T09:00:00.000Z',
    expiresAt: '2026-11-27T08:00:00.000Z',
    clientAddress: '192.168.1.20',
    userAgent: 'Mozilla/5.0 (X11; Linux x86_64) Firefox/140.0',
    current: false,
    ...partial,
  };
}

const SESSIONS: SessionList = {
  sessions: [
    session({ id: 10, userName: 'ana', current: true, clientAddress: '127.0.0.1' }),
    session({ id: 11, userName: 'bia', userId: 2 }),
  ],
};

function apiError(status: number, code: string, errorClass: string, fields: ApiClientError['fields'] = []) {
  return new ApiClientError({ kind: 'api', code, message: 'Refused.', status, errorClass, requestId: 'req-3', fields });
}

function harness(users: UserList = USERS, sessions: SessionList = SESSIONS) {
  const api = {
    getUsers: vi.fn<AdministrationApi['getUsers']>(() => Promise.resolve(users)),
    createUser: vi.fn<AdministrationApi['createUser']>((request) =>
      Promise.resolve(user({ id: 9, name: request.userName, role: request.role, mustChangePassword: request.mustChangePassword })),
    ),
    setUserRole: vi.fn<AdministrationApi['setUserRole']>(() => Promise.resolve(null)),
    setUserEnabled: vi.fn<AdministrationApi['setUserEnabled']>(() => Promise.resolve(null)),
    resetUserPassword: vi.fn<AdministrationApi['resetUserPassword']>(() => Promise.resolve(null)),
    deleteUser: vi.fn<AdministrationApi['deleteUser']>(() => Promise.resolve(null)),
    revokeUserSessions: vi.fn<AdministrationApi['revokeUserSessions']>(() => Promise.resolve({ revoked: 2 })),
    getSessions: vi.fn<AdministrationApi['getSessions']>(() => Promise.resolve(sessions)),
    revokeSession: vi.fn<AdministrationApi['revokeSession']>(() => Promise.resolve(null)),
    revokeOtherSessions: vi.fn<AdministrationApi['revokeOtherSessions']>(() => Promise.resolve({ revoked: 1 })),
  } satisfies AdministrationApi;
  return api;
}

async function open(api: AdministrationApi, language: Language = 'en') {
  // No timer turn between keystrokes: these tests type about a hundred characters, which took
  // two seconds alone and passed the five-second limit of a test in a loaded full run.
  const events = userEvent.setup({ delay: null });
  render(
    <TestProviders language={language}>
      <AdministrationPage api={api} />
    </TestProviders>,
  );
  await screen.findByRole('table');
  return events;
}

function row(name: string) {
  const found = screen.getByRole('rowheader', { name: new RegExp(`^${name}`) }).closest('tr');
  if (found === null) throw new Error('row');
  return found;
}

describe('the administration samples', () => {
  it('are accepted by the guards and refused when a field is wrong', () => {
    expect(isUserList(USERS)).toBe(true);
    expect(isUserList({ ...USERS, roles: ['root'] })).toBe(false);
    expect(isUserList({ users: [{ ...USERS.users[0], enabled: 'yes' }], roles: [] })).toBe(false);
    expect(isUserCreated(USERS.users[0])).toBe(true);
    expect(isSessionList(SESSIONS)).toBe(true);
    expect(isSessionList({ sessions: [{ ...SESSIONS.sessions[0], current: 1 }] })).toBe(false);
    expect(isRevokedSessions({ revoked: 2 })).toBe(true);
    expect(isRevokedSessions({})).toBe(false);
  });
});

describe('the Users tab', () => {
  it('lists every user with role, state, last sign-in and live sessions', async () => {
    await open(harness());
    expect(screen.getByRole('heading', { level: 1, name: 'Administration' })).toBeInTheDocument();
    const ana = row('ana');
    expect(within(ana).getByRole('combobox', { name: 'Role of ana' })).toHaveValue('admin');
    expect(within(ana).getByText('Enabled')).toBeInTheDocument();
    expect(ana).toHaveTextContent('Nov');
    expect(within(row('caio')).getByText('Disabled')).toBeInTheDocument();
    expect(within(row('caio')).getByText('Must change password')).toBeInTheDocument();
    expect(within(row('caio')).getByText('Never')).toBeInTheDocument();
    expect(within(ana).getAllByRole('cell')[3]).toHaveTextContent('2');
  });

  it('adds a user with the required checks and the change of the first password on by default', async () => {
    const api = harness();
    const events = await open(api);
    await events.click(screen.getByRole('button', { name: 'Add user' }));
    const dialog = screen.getByRole('dialog');
    await events.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(within(dialog).getByText('Enter a user name.')).toBeInTheDocument();
    expect(api.createUser).not.toHaveBeenCalled();
    await events.type(within(dialog).getByLabelText(/^User name/), 'bad name');
    await events.type(within(dialog).getByLabelText(/^First password/), 'short');
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), 'short');
    await events.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(within(dialog).getByText(/^Use 3 to 32 letters/)).toBeInTheDocument();
    expect(within(dialog).getByText('The password must have at least 12 characters.')).toBeInTheDocument();
    await events.clear(within(dialog).getByLabelText(/^User name/));
    await events.type(within(dialog).getByLabelText(/^User name/), 'dani');
    await events.clear(within(dialog).getByLabelText(/^First password/));
    await events.type(within(dialog).getByLabelText(/^First password/), GOOD);
    await events.clear(within(dialog).getByLabelText(/^Repeat the password/));
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), `${GOOD}x`);
    await events.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(within(dialog).getByText('The two passwords are not the same.')).toBeInTheDocument();
    await events.clear(within(dialog).getByLabelText(/^Repeat the password/));
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), GOOD);
    await events.selectOptions(within(dialog).getByRole('combobox', { name: 'Role' }), 'operator');
    expect(within(dialog).getByRole('switch', { name: /Must choose a new password/ })).toBeChecked();
    await events.click(within(dialog).getByRole('button', { name: 'Add user' }));
    await waitFor(() => {
      expect(api.createUser).toHaveBeenCalledWith({ userName: 'dani', role: 'operator', password: GOOD, mustChangePassword: true });
    });
    await waitFor(() => {
      expect(screen.queryByRole('dialog')).toBeNull();
    });
    expect(await screen.findByText('User dani was added.')).toBeInTheDocument();
    expect(api.getUsers.mock.calls.length).toBeGreaterThan(1);
  });

  it('shows a user name that exists at the field and keeps the dialog open', async () => {
    const api = harness();
    api.createUser.mockRejectedValueOnce(apiError(409, 'auth.user_exists', 'conflict'));
    const events = await open(api);
    await events.click(screen.getByRole('button', { name: 'Add user' }));
    const dialog = screen.getByRole('dialog');
    await events.type(within(dialog).getByLabelText(/^User name/), 'bia');
    await events.type(within(dialog).getByLabelText(/^First password/), GOOD);
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), GOOD);
    await events.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(await within(dialog).findByText('A user with this name exists.')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('asks before changing a role, which ends the sessions of the user', async () => {
    const api = harness();
    const events = await open(api);
    await events.selectOptions(within(row('bia')).getByRole('combobox'), 'viewer');
    const confirm = screen.getByRole('dialog');
    expect(confirm).toHaveTextContent('Every session of bia ends');
    expect(api.setUserRole).not.toHaveBeenCalled();
    await events.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    expect(api.setUserRole).not.toHaveBeenCalled();
    expect(within(row('bia')).getByRole('combobox')).toHaveValue('operator');
    await events.selectOptions(within(row('bia')).getByRole('combobox'), 'viewer');
    await events.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Confirm' }));
    await waitFor(() => {
      expect(api.setUserRole).toHaveBeenCalledWith(2, 'viewer');
    });
    expect(await screen.findByText('bia is now Viewer; their sessions ended.')).toBeInTheDocument();
  });

  it('disables a user after confirmation and enables one at once', async () => {
    const api = harness();
    const events = await open(api);
    await events.click(within(row('bia')).getByRole('button', { name: 'Disable bia' }));
    await events.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Disable' }));
    await waitFor(() => {
      expect(api.setUserEnabled).toHaveBeenCalledWith(2, false);
    });
    await events.click(within(row('caio')).getByRole('button', { name: 'Enable caio' }));
    await waitFor(() => {
      expect(api.setUserEnabled).toHaveBeenCalledWith(3, true);
    });
  });

  it('says why the last administrator cannot be removed, in the words of the interface', async () => {
    const api = harness();
    api.deleteUser.mockRejectedValueOnce(apiError(409, 'auth.last_administrator', 'conflict'));
    const events = await open(api);
    await events.click(within(row('ana')).getByRole('button', { name: 'Delete ana' }));
    expect(screen.getByRole('dialog')).toHaveTextContent('This cannot be undone.');
    await events.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText(/last enabled administrator cannot be disabled, demoted or removed/)).toBeInTheDocument();
    expect(api.deleteUser).toHaveBeenCalledWith(1);
  });

  it('resets a password with the same checks and tells the user must change it', async () => {
    const api = harness();
    const events = await open(api);
    await events.click(within(row('bia')).getByRole('button', { name: 'Reset the password of bia' }));
    const dialog = screen.getByRole('dialog');
    expect(dialog).toHaveTextContent('must choose a new password at the next sign-in');
    await events.type(within(dialog).getByLabelText(/^Temporary password/), 'bia');
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), 'bia');
    await events.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    expect(within(dialog).getByText('The password must have at least 12 characters.')).toBeInTheDocument();
    expect(api.resetUserPassword).not.toHaveBeenCalled();
    await events.clear(within(dialog).getByLabelText(/^Temporary password/));
    await events.type(within(dialog).getByLabelText(/^Temporary password/), GOOD);
    await events.clear(within(dialog).getByLabelText(/^Repeat the password/));
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), GOOD);
    await events.click(within(dialog).getByRole('button', { name: 'Reset password' }));
    await waitFor(() => {
      expect(api.resetUserPassword).toHaveBeenCalledWith(2, GOOD);
    });
    expect(await screen.findByText('The password of bia was reset.')).toBeInTheDocument();
  });

  it('ends the sessions of one user after confirmation, and not when there are none', async () => {
    const api = harness();
    const events = await open(api);
    expect(within(row('caio')).getByRole('button', { name: 'End the sessions of caio' })).toBeDisabled();
    await events.click(within(row('ana')).getByRole('button', { name: 'End the sessions of ana' }));
    await events.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'End sessions' }));
    await waitFor(() => {
      expect(api.revokeUserSessions).toHaveBeenCalledWith(1);
    });
  });

  it('shows the failure of the list with a retry', async () => {
    const api = harness();
    api.getUsers.mockRejectedValueOnce(apiError(403, 'auth.forbidden', 'not_permitted'));
    render(
      <TestProviders language="en">
        <AdministrationPage api={api} />
      </TestProviders>,
    );
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('the Sessions tab', () => {
  async function openSessions(api: AdministrationApi, language: Language = 'en') {
    const events = await open(api, language);
    await events.click(screen.getByRole('tab', { name: language === 'en' ? 'Sessions' : 'Sessões' }));
    await screen.findByRole('table', { name: language === 'en' ? 'Active sessions' : 'Sessões ativas' });
    return events;
  }

  it('lists the live sessions with device, address, sign-in, last use and end', async () => {
    const api = harness();
    await openSessions(api);
    const panel = screen.getByRole('tabpanel', { name: 'Sessions' });
    const bia = within(panel).getByRole('rowheader', { name: 'bia' }).closest('tr');
    if (bia === null) throw new Error('row');
    expect(bia).toHaveTextContent('Firefox/140.0');
    expect(bia).toHaveTextContent('192.168.1.20');
    expect(within(panel).getByText('This session')).toBeInTheDocument();
    expect(within(panel).getByRole('button', { name: /^End the session of ana/ })).toBeDisabled();
  });

  it('ends one session after confirmation', async () => {
    const api = harness();
    const events = await openSessions(api);
    await events.click(screen.getByRole('button', { name: 'End the session of bia from 192.168.1.20' }));
    expect(screen.getByRole('dialog')).toHaveTextContent('bia is signed out of 192.168.1.20');
    await events.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'End session' }));
    await waitFor(() => {
      expect(api.revokeSession).toHaveBeenCalledWith(11);
    });
    expect(await screen.findByText('The session of bia ended.')).toBeInTheDocument();
  });

  it('ends every other session after confirmation, and says how many', async () => {
    const api = harness();
    const events = await openSessions(api);
    await events.click(screen.getByRole('button', { name: 'End every other session' }));
    expect(screen.getByRole('dialog')).toHaveTextContent('1 other session ends. Your own session stays.');
    await events.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'End session' }));
    await waitFor(() => {
      expect(api.revokeOtherSessions).toHaveBeenCalledTimes(1);
    });
  });

  it('says so when nobody else is signed in and disables the bulk action', async () => {
    const api = harness(USERS, { sessions: [session({ id: 10, userName: 'ana', current: true })] });
    await openSessions(api);
    expect(screen.getByRole('button', { name: 'End every other session' })).toBeDisabled();
    cleanup();
    const events = await open(harness(USERS, { sessions: [] }));
    await events.click(screen.getByRole('tab', { name: 'Sessions' }));
    expect(await screen.findByText('No active session')).toBeInTheDocument();
  });
});

describe('the first access', () => {
  function sessionOf(partial: Partial<Session>): Session {
    return {
      authenticationActive: false,
      user: null,
      ended: false,
      setup: { open: true, codeRequired: true },
      setupAdministrator: vi.fn(() => Promise.resolve()),
      changePassword: vi.fn(() => Promise.resolve()),
      signIn: vi.fn(() => Promise.resolve()),
      signOut: vi.fn(() => Promise.resolve()),
      signOutEverywhere: vi.fn(() => Promise.resolve()),
      ...partial,
    };
  }

  function renderFirstAccess(value: Session, language: Language = 'en') {
    const api = harness();
    render(
      <TestProviders language={language}>
        <SessionContext.Provider value={value}>
          <AdministrationPage api={api} />
        </SessionContext.Provider>
      </TestProviders>,
    );
    return api;
  }

  it('asks for the setup code from another computer and never calls the user list', async () => {
    const value = sessionOf({});
    const api = renderFirstAccess(value);
    const events = userEvent.setup();
    expect(screen.getByRole('heading', { level: 2, name: 'Create the first administrator' })).toBeInTheDocument();
    expect(screen.getByText('This station is open')).toBeInTheDocument();
    expect(screen.getByText(/You are not on the station itself/)).toBeInTheDocument();
    await events.click(screen.getByRole('button', { name: 'Create the administrator' }));
    expect(screen.getByText('Enter the setup code.')).toBeInTheDocument();
    expect(screen.getByText('Enter a user name.')).toBeInTheDocument();
    await events.type(screen.getByLabelText(/^Setup code/), 'abcde-fghij');
    await events.type(screen.getByLabelText(/^User name/), 'owner');
    await events.type(screen.getByLabelText(/^Password/), GOOD);
    await events.type(screen.getByLabelText(/^Repeat the password/), GOOD);
    await events.click(screen.getByRole('button', { name: 'Create the administrator' }));
    await waitFor(() => {
      expect(value.setupAdministrator).toHaveBeenCalledWith({ userName: 'owner', password: GOOD, setupCode: 'abcde-fghij' });
    });
    expect(api.getUsers).not.toHaveBeenCalled();
  });

  it('does not ask for the code on the station itself', async () => {
    const value = sessionOf({ setup: { open: true, codeRequired: false } });
    renderFirstAccess(value);
    const events = userEvent.setup();
    expect(screen.queryByLabelText(/^Setup code/)).toBeNull();
    expect(screen.getByText(/You are on the station itself/)).toBeInTheDocument();
    await events.type(screen.getByLabelText(/^User name/), 'owner');
    await events.type(screen.getByLabelText(/^Password/), GOOD);
    await events.type(screen.getByLabelText(/^Repeat the password/), GOOD);
    await events.click(screen.getByRole('button', { name: 'Create the administrator' }));
    await waitFor(() => {
      expect(value.setupAdministrator).toHaveBeenCalledWith({ userName: 'owner', password: GOOD });
    });
  });

  it('says a wrong or expired code at the field and clears the password', async () => {
    const value = sessionOf({
      setupAdministrator: vi.fn(() => Promise.reject(apiError(403, 'auth.setup_code_invalid', 'not_permitted'))),
    });
    renderFirstAccess(value);
    const events = userEvent.setup();
    await events.type(screen.getByLabelText(/^Setup code/), 'wrong');
    await events.type(screen.getByLabelText(/^User name/), 'owner');
    await events.type(screen.getByLabelText(/^Password/), GOOD);
    await events.type(screen.getByLabelText(/^Repeat the password/), GOOD);
    await events.click(screen.getByRole('button', { name: 'Create the administrator' }));
    expect(await screen.findByText(/The setup code is not valid/)).toBeInTheDocument();
    expect(screen.getByLabelText(/^Password/)).toHaveValue('');
  });

  it('speaks Brazilian Portuguese', () => {
    renderFirstAccess(sessionOf({}), 'pt-BR');
    expect(screen.getByRole('heading', { level: 2, name: 'Criar o primeiro administrador' })).toBeInTheDocument();
    expect(screen.getByLabelText(/^Código de configuração/)).toBeInTheDocument();
  });

  it('says the module is not available when there is no credential store', () => {
    renderFirstAccess(sessionOf({ setup: null }));
    expect(screen.getByText('Administration is not available')).toBeInTheDocument();
  });
});

describe('both languages and accessibility', () => {
  it('shows the Brazilian Portuguese texts of the tables', async () => {
    const api = harness();
    await open(api, 'pt-BR');
    expect(screen.getByRole('heading', { level: 1, name: 'Administration' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Adicionar usuário' })).toBeInTheDocument();
    expect(within(row('caio')).getByText('Desabilitado')).toBeInTheDocument();
    expect(within(row('ana')).getByRole('combobox', { name: 'Perfil de ana' })).toBeInTheDocument();
  });

  it('has no automated accessibility violations in both themes, with the table and with a dialog open', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const events = userEvent.setup();
      const { unmount } = render(
        <TestProviders language="en">
          <AdministrationPage api={harness()} />
        </TestProviders>,
      );
      await screen.findByRole('table');
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      await events.click(screen.getByRole('button', { name: 'Add user' }));
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
