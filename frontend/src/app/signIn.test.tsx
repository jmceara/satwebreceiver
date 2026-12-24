// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, waitFor } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { PERMISSIONS } from './permissions';
import { ApiClientError } from '../api/errors';
import type { SignedIn } from '../api/types';
import { I18nProvider } from '../i18n/I18nProvider';
import type { Language } from '../i18n/language';
import { accessibilityViolations } from '../test/axe';
import { clientExtras, sessionExtras } from '../test/sessionStub';
import { SessionContext, type Session, type SessionClient } from './session';
import { SessionProvider } from './SessionProvider';
import { PASSWORD_MAX_LENGTH, SignInScreen, USER_NAME_MAX_LENGTH, validateSignIn } from './SignInScreen';

const SIGNED_IN: SignedIn = { user: { name: 'ana', role: 'admin' }, permissions: [...PERMISSIONS] };

function apiError(status: number, code: string, errorClass: string, fields: ApiClientError['fields'] = []) {
  return new ApiClientError({ kind: 'api', code, message: 'Refused.', status, errorClass, requestId: 'req-7', fields });
}

function fakeClient(signIn: SessionClient['signIn'] = () => Promise.resolve(SIGNED_IN)) {
  return {
    getSession: vi.fn<SessionClient['getSession']>(() => Promise.resolve({ authenticationActive: true, user: null, permissions: [] })),
    signIn: vi.fn<SessionClient['signIn']>(signIn),
    signOut: vi.fn<SessionClient['signOut']>(() => Promise.resolve(null)),
    signOutEverywhere: vi.fn<SessionClient['signOutEverywhere']>(() => Promise.resolve(null)),
    ...clientExtras(),
  };
}

/** The sign-in screen as the application shows it: under the session state, before the interface. */
async function renderSignIn(client = fakeClient(), language: Language = 'en') {
  const view = render(
    <I18nProvider initialLanguage={language}>
      <SessionProvider client={client}>
        <p>Interface</p>
      </SessionProvider>
    </I18nProvider>,
  );
  await screen.findByRole('heading', { level: 1 });
  return { client, ...view };
}

const userNameInput = () => screen.getByLabelText(/^User name/);
const passwordInput = () => screen.getByLabelText(/^Password/);

beforeEach(() => {
  window.localStorage.clear();
});

describe('the sign-in checks', () => {
  it('ask for both values and refuse values longer than the server accepts, counting characters', () => {
    expect(validateSignIn('', '')).toEqual({
      userName: 'session.signIn.userNameRequired',
      password: 'session.signIn.passwordRequired',
    });
    expect(validateSignIn('a'.repeat(USER_NAME_MAX_LENGTH), 'p'.repeat(PASSWORD_MAX_LENGTH))).toEqual({});
    expect(validateSignIn('a'.repeat(USER_NAME_MAX_LENGTH + 1), 'p'.repeat(PASSWORD_MAX_LENGTH + 1))).toEqual({
      userName: 'session.signIn.userNameTooLong',
      password: 'session.signIn.passwordTooLong',
    });
    // A character outside the basic plane is one character, not two code units.
    expect(validateSignIn('🛰'.repeat(USER_NAME_MAX_LENGTH), '🔑'.repeat(PASSWORD_MAX_LENGTH))).toEqual({});
  });
});

describe('the sign-in screen', () => {
  it('has visible labels bound to the inputs, the autocomplete hints and the focus on the user name', async () => {
    await renderSignIn();
    expect(screen.getByRole('heading', { level: 1, name: 'Sign in' })).toBeInTheDocument();
    expect(userNameInput()).toHaveAttribute('autocomplete', 'username');
    expect(userNameInput()).toHaveAttribute('type', 'text');
    expect(passwordInput()).toHaveAttribute('autocomplete', 'current-password');
    expect(passwordInput()).toHaveAttribute('type', 'password');
    // No length attribute: an over-long value is refused with a message, never cut.
    expect(userNameInput()).not.toHaveAttribute('maxlength');
    expect(passwordInput()).not.toHaveAttribute('maxlength');
    await waitFor(() => {
      expect(userNameInput()).toHaveFocus();
    });
    expect(document.title).toBe('Sign in · SatWebReceiver');
    expect(screen.queryByText('Interface')).toBeNull();
  });

  it('checks the fields before asking the server and moves the focus to the first problem', async () => {
    const user = userEvent.setup();
    const { client } = await renderSignIn();
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(client.signIn).not.toHaveBeenCalled();
    expect(userNameInput()).toBeInvalid();
    expect(userNameInput()).toHaveAccessibleDescription('Enter your user name.');
    expect(passwordInput()).toHaveAccessibleDescription('Enter your password.');
    expect(userNameInput()).toHaveFocus();

    // Pasted, not typed key by key: typing ~200 characters can outlast the test timeout under load.
    await user.click(userNameInput());
    await user.paste('a'.repeat(USER_NAME_MAX_LENGTH + 1));
    await user.click(passwordInput());
    await user.paste('p'.repeat(PASSWORD_MAX_LENGTH + 1));
    await user.click(screen.getByRole('button', { name: 'Sign in' }));
    expect(client.signIn).not.toHaveBeenCalled();
    expect(userNameInput()).toHaveAccessibleDescription('The user name has more than 64 characters.');
    expect(passwordInput()).toHaveAccessibleDescription('The password has more than 128 characters.');
    // Nothing was shortened.
    expect(userNameInput()).toHaveValue('a'.repeat(USER_NAME_MAX_LENGTH + 1));
  });

  it('signs in with Enter, is busy while waiting and then opens the interface', async () => {
    const user = userEvent.setup();
    let finish: (value: SignedIn) => void = () => undefined;
    const client = fakeClient(
      () =>
        new Promise<SignedIn>((resolve) => {
          finish = resolve;
        }),
    );
    await renderSignIn(client);
    await user.type(userNameInput(), 'ana');
    await user.type(passwordInput(), 'correct horse battery{Enter}');
    expect(client.signIn).toHaveBeenCalledWith({ userName: 'ana', password: 'correct horse battery' });
    const button = screen.getByRole('button', { name: 'Signing in…' });
    expect(button).toBeDisabled();
    expect(button.closest('form')).toHaveAttribute('aria-busy', 'true');
    // A second Enter while busy sends nothing more.
    await user.type(passwordInput(), '{Enter}');
    expect(client.signIn).toHaveBeenCalledTimes(1);
    await act(async () => {
      finish(SIGNED_IN);
      await Promise.resolve();
    });
    expect(await screen.findByText('Interface')).toBeInTheDocument();
    expect(screen.queryByRole('heading', { name: 'Sign in' })).toBeNull();
  });

  it('shows one generic message on a failure, announced, and clears the password', async () => {
    const user = userEvent.setup();
    const client = fakeClient(() => Promise.reject(apiError(401, 'auth.sign_in_failed', 'not_authenticated')));
    await renderSignIn(client);
    await user.type(userNameInput(), 'ana');
    await user.type(passwordInput(), 'wrong password value{Enter}');
    const alert = await screen.findByRole('alert');
    expect(alert).toHaveTextContent('The user name or password is not correct.');
    expect(userNameInput()).toHaveValue('ana');
    expect(passwordInput()).toHaveValue('');
    expect(passwordInput()).toHaveFocus();
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeEnabled();
    expect(document.body.textContent).not.toContain('wrong password value');
  });

  it('asks to try again when the server is busy', async () => {
    const user = userEvent.setup();
    const client = fakeClient(() => Promise.reject(apiError(503, 'auth.busy', 'temporarily_unavailable')));
    await renderSignIn(client);
    await user.type(userNameInput(), 'ana');
    await user.type(passwordInput(), 'some password{Enter}');
    expect(await screen.findByRole('alert')).toHaveTextContent('Try again in a moment.');
  });

  it('counts down the wait the server asks for after too many failures, with the button off', async () => {
    const user = userEvent.setup();
    const throttled = new ApiClientError({
      kind: 'api',
      code: 'api.sign_in_throttled',
      message: 'Refused.',
      status: 429,
      errorClass: 'resource_limit_exceeded',
      requestId: 'req-8',
      retryAfterSeconds: 2,
    });
    const client = fakeClient(() => Promise.reject(throttled));
    await renderSignIn(client);
    await user.type(userNameInput(), 'ana');
    await user.type(passwordInput(), 'some password{Enter}');
    const timer = await screen.findByRole('timer');
    expect(timer).toHaveTextContent('Too many failed attempts. You can try again in 2 seconds.');
    expect(screen.getByRole('button', { name: 'Sign in' })).toBeDisabled();
    expect(passwordInput()).toHaveValue('');
    // Enter does nothing while the wait lasts.
    await user.type(passwordInput(), 'another password{Enter}');
    expect(client.signIn).toHaveBeenCalledTimes(1);
    await waitFor(
      () => {
        expect(screen.getByRole('button', { name: 'Sign in' })).toBeEnabled();
      },
      { timeout: 4000 },
    );
    expect(screen.queryByRole('timer')).toBeNull();
  });

  it('puts the problems the server finds on their fields', async () => {
    const user = userEvent.setup();
    const client = fakeClient(() =>
      Promise.reject(
        apiError(400, 'auth.invalid_request', 'invalid_input', [{ field: 'userName', code: 'auth.too_long', message: 'Too long.' }]),
      ),
    );
    await renderSignIn(client);
    await user.type(userNameInput(), 'ana');
    await user.type(passwordInput(), 'some password{Enter}');
    await screen.findByRole('alert');
    expect(userNameInput()).toHaveAccessibleDescription('The user name has more than 64 characters.');
    expect(userNameInput()).toHaveFocus();
  });

  it('speaks Brazilian Portuguese', async () => {
    const user = userEvent.setup();
    const client = fakeClient(() => Promise.reject(apiError(401, 'auth.sign_in_failed', 'not_authenticated')));
    await renderSignIn(client, 'pt-BR');
    expect(screen.getByRole('heading', { level: 1, name: 'Entrar' })).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Entrar' }));
    expect(screen.getByLabelText(/^Nome de usuário/)).toHaveAccessibleDescription('Informe seu nome de usuário.');
    await user.type(screen.getByLabelText(/^Nome de usuário/), 'ana');
    await user.type(screen.getByLabelText(/^Senha/), 'senha errada{Enter}');
    expect(await screen.findByRole('alert')).toHaveTextContent('O nome de usuário ou a senha não está correto.');
  });

  it('has no automated accessibility violations in both themes, with and without an error', async () => {
    const session: Session = {
      authenticationActive: true,
      user: null,
      ended: true,
      signIn: () => Promise.reject(apiError(401, 'auth.sign_in_failed', 'not_authenticated')),
      signOut: () => Promise.resolve(),
      signOutEverywhere: () => Promise.resolve(),
      ...sessionExtras(),
    };
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const user = userEvent.setup();
      const { unmount } = render(
        <I18nProvider initialLanguage="en">
          <SessionContext.Provider value={session}>
            <SignInScreen />
          </SessionContext.Provider>
        </I18nProvider>,
      );
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      await user.click(screen.getByRole('button', { name: 'Sign in' }));
      expect(await accessibilityViolations(document.body), `${theme}, invalid`).toEqual([]);
      await user.type(userNameInput(), 'ana');
      await user.type(passwordInput(), 'x{Enter}');
      await waitFor(() => {
        expect(screen.getByRole('alert')).toBeInTheDocument();
      });
      expect(await accessibilityViolations(document.body), `${theme}, failed`).toEqual([]);
      unmount();
    }
    delete document.documentElement.dataset.theme;
  });
});
