// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient, NOT_AUTHENTICATED_CODE } from './client';
import { ApiClientError } from './errors';
import { isAuthSession, isSignedIn } from './guards';

function reply(status: number, body?: unknown): Response {
  return body === undefined
    ? new Response(null, { status })
    : new Response(JSON.stringify(body), { status, headers: { 'Content-Type': 'application/json' } });
}

function error(status: number, code: string, errorClass: string, fields?: unknown[]): Response {
  return reply(status, {
    error: { code, class: errorClass, message: 'Refused.', requestId: 'req-1', ...(fields === undefined ? {} : { fields }) },
  });
}

function clientAnswering(response: () => Response) {
  const fetchMock = vi.fn<typeof fetch>(() => Promise.resolve(response()));
  const onNotAuthenticated = vi.fn<(error: ApiClientError) => void>();
  return { client: createApiClient({ fetch: fetchMock, onNotAuthenticated }), fetchMock, onNotAuthenticated };
}

async function failureOf(promise: Promise<unknown>): Promise<ApiClientError> {
  try {
    await promise;
  } catch (caught) {
    expect(caught).toBeInstanceOf(ApiClientError);
    return caught as ApiClientError;
  }
  throw new Error('the request was expected to fail');
}

describe('the session guards', () => {
  it('accept the documented shapes', () => {
    expect(isAuthSession({ authenticationActive: false, user: null, permissions: ['dashboard.view'] })).toBe(true);
    expect(isAuthSession({ authenticationActive: true, user: { name: 'ana', role: 'admin' }, permissions: [] })).toBe(true);
    expect(isAuthSession({ authenticationActive: true, user: null })).toBe(false);
    expect(isAuthSession({ authenticationActive: true, user: null, permissions: [1] })).toBe(false);
    expect(isSignedIn({ user: { name: 'ana', role: 'operator' }, permissions: ['sdr.view'] })).toBe(true);
    expect(isSignedIn({ user: { name: 'ana', role: 'operator' } })).toBe(false);
  });

  it('refuse an unknown role, a missing flag or a missing user', () => {
    expect(isAuthSession({ authenticationActive: true, user: { name: 'ana', role: 'root' } })).toBe(false);
    expect(isAuthSession({ user: null })).toBe(false);
    expect(isAuthSession({ authenticationActive: true })).toBe(false);
    expect(isSignedIn({ user: null })).toBe(false);
  });
});

describe('getSession', () => {
  it('asks the public session resource with a plain GET', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, { authenticationActive: true, user: null, permissions: [] }));
    await expect(client.getSession()).resolves.toEqual({ authenticationActive: true, user: null, permissions: [] });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/auth/session');
    expect(init?.method).toBe('GET');
    expect(init?.credentials).toBe('same-origin');
  });
});

describe('signIn', () => {
  it('posts the user name and password as JSON, same origin, and returns the user', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, { user: { name: 'ana', role: 'admin' }, permissions: [] }));
    const signedIn = await client.signIn({ userName: 'ana', password: 'correct horse battery' });
    expect(signedIn.user).toEqual({ name: 'ana', role: 'admin' });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/auth/sign-in');
    expect(init?.method).toBe('POST');
    expect(init?.credentials).toBe('same-origin');
    expect(init?.headers).toMatchObject({ 'Content-Type': 'application/json' });
    expect(JSON.parse(init?.body as string)).toEqual({ userName: 'ana', password: 'correct horse battery' });
  });

  it('sends only the two members of the contract', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, { user: { name: 'ana', role: 'viewer' }, permissions: [] }));
    const extra = { userName: 'ana', password: 'secret value', remember: true };
    await client.signIn(extra);
    expect(Object.keys(JSON.parse(fetchMock.mock.calls[0]?.[1]?.body as string) as object)).toEqual(['userName', 'password']);
  });

  it('turns the generic failure into a typed error and does not report an ended session', async () => {
    const { client, onNotAuthenticated } = clientAnswering(() => error(401, 'auth.sign_in_failed', 'not_authenticated'));
    const failure = await failureOf(client.signIn({ userName: 'ana', password: 'wrong password' }));
    expect(failure.code).toBe('auth.sign_in_failed');
    expect(failure.status).toBe(401);
    expect(failure.message).not.toContain('wrong password');
    expect(onNotAuthenticated).not.toHaveBeenCalled();
  });

  it('keeps the field problems of an invalid request', async () => {
    const { client } = clientAnswering(() =>
      error(400, 'auth.invalid_request', 'invalid_input', [{ field: 'userName', code: 'auth.required', message: 'Required.' }]),
    );
    const failure = await failureOf(client.signIn({ userName: '', password: 'x' }));
    expect(failure.fields).toEqual([{ field: 'userName', code: 'auth.required', message: 'Required.' }]);
  });
});

describe('signOut and changePassword', () => {
  it('signOut posts to the sign-out resource and accepts 204', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(204));
    await expect(client.signOut()).resolves.toBeNull();
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/auth/sign-out');
    expect(init?.method).toBe('POST');
  });

  it('signOutEverywhere posts to its resource and accepts 204', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(204));
    await expect(client.signOutEverywhere()).resolves.toBeNull();
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/auth/sign-out-everywhere');
    expect(init?.method).toBe('POST');
  });

  it('changePassword puts both passwords and accepts 204', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(204));
    await expect(client.changePassword({ currentPassword: 'old password 1', newPassword: 'new password 22' })).resolves.toBeNull();
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(url).toBe('/api/v1/auth/password');
    expect(init?.method).toBe('PUT');
    expect(JSON.parse(init?.body as string)).toEqual({ currentPassword: 'old password 1', newPassword: 'new password 22' });
  });

  it('changePassword reports the policy problem on its field', async () => {
    const { client } = clientAnswering(() =>
      error(400, 'auth.password_policy', 'invalid_input', [
        { field: 'newPassword', code: 'auth.password_too_short', message: 'Too short.' },
      ]),
    );
    const failure = await failureOf(client.changePassword({ currentPassword: 'a', newPassword: 'b' }));
    expect(failure.code).toBe('auth.password_policy');
    expect(failure.fields[0]?.code).toBe('auth.password_too_short');
  });
});

describe('a request without a session', () => {
  it('reports the ended session and still throws to the caller', async () => {
    const { client, onNotAuthenticated } = clientAnswering(() => error(401, NOT_AUTHENTICATED_CODE, 'not_authenticated'));
    const failure = await failureOf(client.getMonitorSnapshot());
    expect(failure.code).toBe(NOT_AUTHENTICATED_CODE);
    expect(onNotAuthenticated).toHaveBeenCalledTimes(1);
    expect(onNotAuthenticated.mock.calls[0]?.[0]).toBe(failure);
  });

  it('is not confused with another refusal', async () => {
    const { client, onNotAuthenticated } = clientAnswering(() => error(403, 'auth.not_permitted', 'not_permitted'));
    await failureOf(client.getMonitorSnapshot());
    expect(onNotAuthenticated).not.toHaveBeenCalled();
  });
});

describe('the administration resources (task 173)', () => {
  const user = {
    id: 2,
    name: 'bia',
    role: 'operator',
    enabled: true,
    createdAt: '2026-11-20T10:00:00.000Z',
    lastSignInAt: null,
    mustChangePassword: true,
    sessions: 0,
  };

  it('sends the first-access request with the code only when there is one', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(200, { user: { name: 'owner', role: 'admin' }, permissions: [] }));
    await client.setupAdministrator({ userName: 'owner', password: 'a long enough password', setupCode: 'ABCDE-FGHIJ' });
    await client.setupAdministrator({ userName: 'owner', password: 'a long enough password', setupCode: '' });
    await client.setupAdministrator({ userName: 'owner', password: 'a long enough password' });
    const bodies = fetchMock.mock.calls.map(([, init]) => JSON.parse(init?.body as string) as unknown);
    expect(bodies).toEqual([
      { userName: 'owner', password: 'a long enough password', setupCode: 'ABCDE-FGHIJ' },
      { userName: 'owner', password: 'a long enough password' },
      { userName: 'owner', password: 'a long enough password' },
    ]);
    expect(fetchMock.mock.calls.every(([url, init]) => url === '/api/v1/auth/setup' && init?.method === 'POST')).toBe(true);
  });

  it('refuses a wrong setup code with the error of the server', async () => {
    const { client } = clientAnswering(() => error(403, 'auth.setup_code_invalid', 'not_permitted'));
    const failure = await failureOf(client.setupAdministrator({ userName: 'owner', password: 'x' }));
    expect(failure.code).toBe('auth.setup_code_invalid');
    expect(failure.status).toBe(403);
  });

  it('reads the users and the sessions', async () => {
    const users = clientAnswering(() => reply(200, { users: [user], roles: ['viewer', 'operator', 'admin'] }));
    await expect(users.client.getUsers()).resolves.toMatchObject({ users: [{ name: 'bia' }] });
    expect(users.fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/users');
    const sessions = clientAnswering(() => reply(200, { sessions: [] }));
    await expect(sessions.client.getSessions()).resolves.toEqual({ sessions: [] });
    expect(sessions.fetchMock.mock.calls[0]?.[0]).toBe('/api/v1/sessions');
    const bad = clientAnswering(() => reply(200, { users: [{ ...user, role: 'root' }], roles: [] }));
    expect((await failureOf(bad.client.getUsers())).code).toBe('client.malformed_response');
  });

  it('sends each change to its own resource with only the members of the contract', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(204));
    const none = clientAnswering(() => reply(200, { revoked: 3 }));
    await client.setUserRole(7, 'viewer');
    await client.setUserEnabled(7, false);
    await client.resetUserPassword(7, 'a long enough password');
    await client.deleteUser(7);
    await client.revokeSession(11);
    const calls = fetchMock.mock.calls.map(([url, init]) => [init?.method, url, init?.body === undefined ? null : (JSON.parse(init.body as string) as unknown)]);
    expect(calls).toEqual([
      ['PUT', '/api/v1/users/7/role', { role: 'viewer' }],
      ['PUT', '/api/v1/users/7/enabled', { enabled: false }],
      ['PUT', '/api/v1/users/7/password', { password: 'a long enough password' }],
      ['DELETE', '/api/v1/users/7', null],
      ['DELETE', '/api/v1/sessions/11', null],
    ]);
    await expect(none.client.revokeUserSessions(7)).resolves.toEqual({ revoked: 3 });
    await expect(none.client.revokeOtherSessions()).resolves.toEqual({ revoked: 3 });
    expect(none.fetchMock.mock.calls.map(([url, init]) => [init?.method, url])).toEqual([
      ['DELETE', '/api/v1/users/7/sessions'],
      ['DELETE', '/api/v1/sessions'],
    ]);
  });

  it('creates a user with the four members and reads the created one', async () => {
    const { client, fetchMock } = clientAnswering(() => reply(201, user));
    const created = await client.createUser({ userName: 'bia', role: 'operator', password: 'a long enough password', mustChangePassword: true });
    expect(created.name).toBe('bia');
    expect(JSON.parse(fetchMock.mock.calls[0]?.[1]?.body as string)).toEqual({
      userName: 'bia',
      role: 'operator',
      password: 'a long enough password',
      mustChangePassword: true,
    });
  });
});
