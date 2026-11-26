// SPDX-License-Identifier: GPL-3.0-or-later

import { cleanup, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import { isRevokedSessions, isSessionList, isUserCreated, isUserList } from '../../api/guards';
import type { SessionList, SessionSummary, UserList, UserSummary } from '../../api/types';
import { PermissionsProvider } from '../../app/permissions';
import { SessionContext, type Session } from '../../app/session';
import type { Language } from '../../i18n/language';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { renderCollectionScreen, type StyleOptions } from '../../test/collection';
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

/** A signed-in session with authentication active. */
function signedIn(name: string): Session {
  return {
    authenticationActive: true,
    user: { name, role: 'admin' },
    ended: false,
    setup: { open: false, codeRequired: false },
    setupAdministrator: vi.fn(() => Promise.resolve()),
    changePassword: vi.fn(() => Promise.resolve()),
    signIn: vi.fn(() => Promise.resolve()),
    signOut: vi.fn(() => Promise.resolve()),
    signOutEverywhere: vi.fn(() => Promise.resolve()),
  };
}

async function open(api: AdministrationApi, options: StyleOptions = {}) {
  // No timer turn between keystrokes: these tests type about a hundred characters, which took
  // two seconds alone and passed the five-second limit of a test in a loaded full run.
  const events = userEvent.setup({ delay: null });
  const view = renderCollectionScreen(<AdministrationPage api={api} />, 'administration', options);
  // Every style draws its surface once the users are read; a section opened from the address may name nobody else.
  await waitFor(() => {
    expect(document.querySelector('[data-style]')).not.toBeNull();
  });
  return { events, ...view };
}

/** The detail of the chosen user (the section drawn by the detail body). */
function detail() {
  const found = document.querySelector<HTMLElement>('.detail-body');
  if (found === null) throw new Error('detail');
  return found;
}

/** The facts of the Overview, by label. */
function fact(label: string) {
  const term = within(detail()).getByText(label);
  const row = term.closest('.detail-fact, tr, div');
  if (row === null) throw new Error('fact');
  return row as HTMLElement;
}

/** The confirmation dialog, by its title. */
function confirmation(title: string | RegExp) {
  return screen.getByRole('dialog', { name: title });
}

describe('the users screen (a collection screen since task 333)', () => {
  it('lists every user with state, role, last sign-in and live sessions, and opens the first one', async () => {
    const { router } = await open(harness());
    expect(screen.getByRole('heading', { level: 1, name: 'Administration' })).toBeInTheDocument();
    for (const name of ['ana', 'bia', 'caio']) expect(screen.getAllByText(name).length).toBeGreaterThan(0);
    expect(router.state.location.pathname).toBe('/administration');
    // ana is shown first: her overview.
    expect(fact('Role')).toHaveTextContent('Administrator');
    expect(fact('State')).toHaveTextContent('Enabled');
    expect(fact('Last sign-in')).toHaveTextContent('Nov');
    expect(fact('Sessions')).toHaveTextContent('2');
    expect(screen.getByRole('tab', { name: 'Role' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Sessions' })).toBeInTheDocument();
  });

  it('shows a disabled user as Stopped, with the reason, and the password change as an alert', async () => {
    await open(harness(), { path: '/administration/caio' });
    expect(screen.getAllByText('Disabled').length).toBeGreaterThan(0);
    expect(fact('State')).toHaveTextContent('Disabled');
    expect(fact('Last sign-in')).toHaveTextContent('Never');
    expect(fact('Password')).toHaveTextContent('Must change password');
    expect(screen.getByText('caio must choose a new password at the next sign-in.')).toBeInTheDocument();
  });

  it('marks the signed-in user with the You tag', async () => {
    const api = harness();
    renderCollectionScreen(
      <SessionContext.Provider value={signedIn('ana')}>
        <AdministrationPage api={api} />
      </SessionContext.Provider>,
      'administration',
    );
    await screen.findAllByText('caio');
    expect(screen.getAllByText('You').length).toBeGreaterThan(0);
  });

  it('adds a user with the required checks and the change of the first password on by default', async () => {
    const api = harness();
    const { events, router } = await open(api);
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
    // The new user is opened.
    expect(router.state.location.pathname).toBe('/administration/dani');
  });

  it('shows a user name that exists at the field and keeps the dialog open', async () => {
    const api = harness();
    api.createUser.mockRejectedValueOnce(apiError(409, 'auth.user_exists', 'conflict'));
    const { events } = await open(api);
    await events.click(screen.getByRole('button', { name: 'Add user' }));
    const dialog = screen.getByRole('dialog');
    await events.type(within(dialog).getByLabelText(/^User name/), 'bia');
    await events.type(within(dialog).getByLabelText(/^First password/), GOOD);
    await events.type(within(dialog).getByLabelText(/^Repeat the password/), GOOD);
    await events.click(within(dialog).getByRole('button', { name: 'Add user' }));
    expect(await within(dialog).findByText('A user with this name exists.')).toBeInTheDocument();
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('saves a new role from the Role section after a confirmation, which ends the sessions of the user', async () => {
    const api = harness();
    const { events } = await open(api, { path: '/administration/bia/role' });
    expect(within(detail()).getByText(/always keeps one enabled administrator/)).toBeInTheDocument();
    const role = within(detail()).getByRole('combobox', { name: 'Role of bia' });
    expect(role).toHaveValue('operator');
    await events.selectOptions(role, 'viewer');
    await events.click(within(detail()).getByRole('button', { name: 'Save' }));
    const confirm = confirmation('Change the role of bia?');
    expect(confirm).toHaveTextContent('Every session of bia ends');
    await events.click(within(confirm).getByRole('button', { name: 'Cancel' }));
    expect(api.setUserRole).not.toHaveBeenCalled();
    // The edit stays, so the save can be asked again.
    expect(within(detail()).getByRole('combobox', { name: 'Role of bia' })).toHaveValue('viewer');
    await events.click(within(detail()).getByRole('button', { name: 'Save' }));
    await events.click(within(confirmation('Change the role of bia?')).getByRole('button', { name: 'Confirm' }));
    await waitFor(() => {
      expect(api.setUserRole).toHaveBeenCalledWith(2, 'viewer');
    });
    expect(await screen.findByText('bia is now Viewer; their sessions ended.')).toBeInTheDocument();
  });

  it('shows the refusal of a role change in the Role section', async () => {
    const api = harness();
    api.setUserRole.mockRejectedValueOnce(apiError(409, 'auth.last_administrator', 'conflict'));
    const { events } = await open(api, { path: '/administration/ana/role' });
    await events.selectOptions(within(detail()).getByRole('combobox', { name: 'Role of ana' }), 'viewer');
    await events.click(within(detail()).getByRole('button', { name: 'Save' }));
    await events.click(within(confirmation('Change the role of ana?')).getByRole('button', { name: 'Confirm' }));
    expect(await within(detail()).findByText(/last enabled administrator cannot be disabled, demoted or removed/)).toBeInTheDocument();
  });

  it('disables a user after confirmation and enables one at once', async () => {
    const api = harness();
    const { events } = await open(api, { path: '/administration/bia' });
    await events.click(screen.getByRole('button', { name: 'Disable' }));
    await events.click(within(confirmation('Disable bia?')).getByRole('button', { name: 'Disable' }));
    await waitFor(() => {
      expect(api.setUserEnabled).toHaveBeenCalledWith(2, false);
    });
    cleanup();
    const second = await open(api, { path: '/administration/caio' });
    await second.events.click(screen.getByRole('button', { name: 'Enable' }));
    await waitFor(() => {
      expect(api.setUserEnabled).toHaveBeenCalledWith(3, true);
    });
  });

  it('says why the last administrator cannot be removed, in the words of the interface', async () => {
    const api = harness();
    api.deleteUser.mockRejectedValueOnce(apiError(409, 'auth.last_administrator', 'conflict'));
    const { events, router } = await open(api, { path: '/administration/ana' });
    await events.click(screen.getByRole('button', { name: 'Delete' }));
    expect(confirmation('Delete ana?')).toHaveTextContent('This cannot be undone.');
    await events.click(within(confirmation('Delete ana?')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText(/last enabled administrator cannot be disabled, demoted or removed/)).toBeInTheDocument();
    expect(api.deleteUser).toHaveBeenCalledWith(1);
    // A refused removal keeps the user open.
    expect(router.state.location.pathname).toBe('/administration/ana');
  });

  it('returns to the list after a user is deleted', async () => {
    const api = harness();
    const { events, router } = await open(api, { path: '/administration/bia' });
    await events.click(screen.getByRole('button', { name: 'Delete' }));
    await events.click(within(confirmation('Delete bia?')).getByRole('button', { name: 'Delete' }));
    expect(await screen.findByText('User bia was deleted.')).toBeInTheDocument();
    expect(api.deleteUser).toHaveBeenCalledWith(2);
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/administration');
    });
  });

  it('resets a password with the same checks and tells the user must change it', async () => {
    const api = harness();
    const { events } = await open(api, { path: '/administration/bia' });
    await events.click(screen.getByRole('button', { name: 'Reset password' }));
    const dialog = confirmation('Reset the password of bia');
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
    const first = await open(api, { path: '/administration/caio' });
    expect(screen.getByRole('button', { name: 'End sessions' })).toBeDisabled();
    first.unmount();
    const { events } = await open(api, { path: '/administration/ana' });
    await events.click(screen.getByRole('button', { name: 'End sessions' }));
    await events.click(within(confirmation('End the sessions of ana?')).getByRole('button', { name: 'End sessions' }));
    await waitFor(() => {
      expect(api.revokeUserSessions).toHaveBeenCalledWith(1);
    });
  });

  it('shows the failure of the list with a retry', async () => {
    const api = harness();
    api.getUsers.mockRejectedValueOnce(apiError(403, 'auth.forbidden', 'not_permitted'));
    renderCollectionScreen(<AdministrationPage api={api} />, 'administration');
    expect(await screen.findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });

  it('shows the not found state for an unknown user or section', async () => {
    const first = await open(harness(), { path: '/administration/nobody' });
    expect(screen.getByText('Nothing named “nobody” is listed here.')).toBeInTheDocument();
    first.unmount();
    await open(harness(), { path: '/administration/ana/nothing' });
    expect(screen.getByText('There is no section “nothing” here.')).toBeInTheDocument();
  });

  it('offers no change to a person without users.manage, and shows the role as a fact', async () => {
    const api = harness();
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['administration.view'])}>
        <AdministrationPage api={api} />
      </PermissionsProvider>,
      'administration',
      { path: '/administration/bia/role' },
    );
    await screen.findAllByText('caio');
    expect(screen.queryByRole('button', { name: 'Add user' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Disable' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'End every other session' })).toBeNull();
    expect(within(detail()).queryByRole('combobox')).toBeNull();
    expect(within(detail()).getByText('Operator')).toBeInTheDocument();
  });
});

describe('the Sessions section', () => {
  it('lists the live sessions of the user with device, address, sign-in, last use and end', async () => {
    await open(harness(), { path: '/administration/bia/sessions' });
    const bia = within(detail()).getByRole('rowheader', { name: /Firefox\/140.0/ }).closest('tr');
    if (bia === null) throw new Error('row');
    expect(bia).toHaveTextContent('192.168.1.20');
    expect(within(detail()).getByRole('table', { name: 'Active sessions of bia' })).toBeInTheDocument();
    cleanup();
    await open(harness(), { path: '/administration/ana/sessions' });
    expect(within(detail()).getByText('This session')).toBeInTheDocument();
    expect(within(detail()).getByRole('button', { name: /^End the session of ana/ })).toBeDisabled();
  });

  it('ends one session after confirmation', async () => {
    const api = harness();
    const { events } = await open(api, { path: '/administration/bia/sessions' });
    await events.click(screen.getByRole('button', { name: 'End the session of bia from 192.168.1.20' }));
    expect(confirmation('End this session?')).toHaveTextContent('bia is signed out of 192.168.1.20');
    await events.click(within(confirmation('End this session?')).getByRole('button', { name: 'End session' }));
    await waitFor(() => {
      expect(api.revokeSession).toHaveBeenCalledWith(11);
    });
    expect(await screen.findByText('The session of bia ended.')).toBeInTheDocument();
  });

  it('ends every other session after confirmation, and says how many', async () => {
    const api = harness();
    const { events } = await open(api);
    await events.click(screen.getByRole('button', { name: 'End every other session' }));
    expect(confirmation('End every other session?')).toHaveTextContent('1 other session ends. Your own session stays.');
    await events.click(within(confirmation('End every other session?')).getByRole('button', { name: 'End session' }));
    await waitFor(() => {
      expect(api.revokeOtherSessions).toHaveBeenCalledTimes(1);
    });
  });

  it('says so when the user is signed in nowhere and disables the bulk action when nobody else is', async () => {
    const api = harness(USERS, { sessions: [session({ id: 10, userName: 'ana', current: true })] });
    await open(api, { path: '/administration/bia/sessions' });
    expect(screen.getByRole('button', { name: 'End every other session' })).toBeDisabled();
    expect(within(detail()).getByText('bia is not signed in anywhere.')).toBeInTheDocument();
  });

  it('shows the failure of the sessions in the section with a retry', async () => {
    const api = harness();
    api.getSessions.mockRejectedValueOnce(apiError(403, 'auth.forbidden', 'not_permitted'));
    await open(api, { path: '/administration/bia/sessions' });
    expect(await within(detail()).findByRole('button', { name: 'Try again' })).toBeInTheDocument();
  });
});

describe('the layout styles', () => {
  it.each(['list-detail', 'table-panel', 'item-page', 'levels'] as const)('lists, opens and changes a user in the %s style', async (style) => {
    const api = harness();
    const list = await open(api, { style });
    expect(document.querySelector(`[data-style="${style}"]`)).not.toBeNull();
    for (const name of ['ana', 'bia', 'caio']) expect(screen.getAllByText(name).length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: /Add user/ }).length).toBeGreaterThan(0);
    list.unmount();

    // The actions of a user, with their confirmation.
    const item = await open(api, { style, path: '/administration/bia' });
    expect(screen.getAllByText('Operator').length).toBeGreaterThan(0);
    await item.events.click(screen.getByRole('button', { name: 'Disable' }));
    await item.events.click(within(confirmation('Disable bia?')).getByRole('button', { name: 'Disable' }));
    await waitFor(() => {
      expect(api.setUserEnabled).toHaveBeenCalledWith(2, false);
    });
    item.unmount();

    // The Role section: the save asks first.
    const role = await open(api, { style, path: '/administration/bia/role' });
    if (style === 'levels') await role.events.click(screen.getByRole('button', { name: /^Role/ }));
    await role.events.selectOptions(screen.getByRole('combobox', { name: 'Role of bia' }), 'admin');
    await role.events.click(screen.getByRole('button', { name: 'Save' }));
    await role.events.click(within(confirmation('Change the role of bia?')).getByRole('button', { name: 'Confirm' }));
    await waitFor(() => {
      expect(api.setUserRole).toHaveBeenCalledWith(2, 'admin');
    });
    role.unmount();

    // The Sessions section.
    await open(api, { style, path: '/administration/bia/sessions' });
    expect(screen.getByRole('button', { name: 'End the session of bia from 192.168.1.20' })).toBeEnabled();
  });

  it('keeps the address of a user and its section', async () => {
    const { router } = await open(harness(), { path: '/administration/caio/sessions' });
    expect(router.state.location.pathname).toBe('/administration/caio/sessions');
    expect(screen.getByRole('tab', { name: 'Sessions', selected: true })).toBeInTheDocument();
  });
});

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
  it('shows the Brazilian Portuguese texts of the screen', async () => {
    await open(harness(), { language: 'pt-BR', path: '/administration/ana/role' });
    expect(screen.getByRole('heading', { level: 1, name: 'Administration' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Adicionar usuário' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Sessões' })).toBeInTheDocument();
    expect(screen.getByRole('combobox', { name: 'Perfil de ana' })).toBeInTheDocument();
    cleanup();
    await open(harness(), { language: 'pt-BR', path: '/administration/caio' });
    expect(screen.getAllByText('Desabilitado').length).toBeGreaterThan(0);
  });

  it('has the same administration keys in both languages', () => {
    const keys = (language: 'en' | 'pt-BR') => [...CATALOGS[language].keys()].filter((key) => key.startsWith('administration.')).sort();
    expect(keys('pt-BR')).toEqual(keys('en'));
  });

  it('has no automated accessibility violations in both themes, with the screen, the sessions and a dialog open', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const first = await open(harness(), { path: '/administration/bia/sessions' });
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      await first.events.click(screen.getByRole('button', { name: 'Add user' }));
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      first.unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
