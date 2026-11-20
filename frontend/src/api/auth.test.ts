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
