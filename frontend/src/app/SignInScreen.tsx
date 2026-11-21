// SPDX-License-Identifier: GPL-3.0-or-later

import { LogIn, SatelliteDish } from 'lucide-react';
import { useEffect, useId, useRef, useState, type SyntheticEvent } from 'react';

import { isApiClientError } from '../api/errors';
import { presentApiError } from '../api/present';
import { Alert } from '../components/Alert';
import { Button } from '../components/Button';
import { Field } from '../components/Field';
import { Icon } from '../components/Icon';
import { Input } from '../components/Input';
import type { TranslationKey } from '../i18n/catalog';
import { useI18n } from '../i18n/useI18n';
import { useSession } from './session';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

/** Longest user name the server accepts, in characters (Unicode code points). */
export const USER_NAME_MAX_LENGTH = 64;
/** Longest password the server accepts, in characters (Unicode code points). */
export const PASSWORD_MAX_LENGTH = 128;

type SignInField = 'userName' | 'password';

/** The problem of each field, as a catalog key. */
export type SignInProblems = Partial<Record<SignInField, TranslationKey>>;

/** Codes of the answers that ask to wait before signing in again (task 121). */
const WAIT_CODES: ReadonlySet<string> = new Set(['api.sign_in_throttled', 'api.rate_limited']);

/** The seconds a sign-in failure asks to wait, or `null` when it asks for none. */
export function signInWaitSeconds(error: unknown): number | null {
  if (!isApiClientError(error) || !WAIT_CODES.has(error.code)) return null;
  return Math.max(error.retryAfterSeconds ?? 1, 1);
}

/** Length in Unicode code points, as the server counts it. */
const characters = (text: string) => Array.from(text).length;

/**
 * The checks the server also makes: both values present and not longer than its limits. A value is
 * never shortened to fit: an over-long one is refused with a message.
 */
export function validateSignIn(userName: string, password: string): SignInProblems {
  const problems: SignInProblems = {};
  if (userName === '') problems.userName = 'session.signIn.userNameRequired';
  else if (characters(userName) > USER_NAME_MAX_LENGTH) problems.userName = 'session.signIn.userNameTooLong';
  if (password === '') problems.password = 'session.signIn.passwordRequired';
  else if (characters(password) > PASSWORD_MAX_LENGTH) problems.password = 'session.signIn.passwordTooLong';
  return problems;
}

/** The field problems of an `auth.invalid_request` answer, in the words of the client-side checks. */
function serverProblems(error: unknown): SignInProblems {
  if (!isApiClientError(error)) return {};
  const problems: SignInProblems = {};
  for (const problem of error.fields) {
    if (problem.field === 'userName') {
      problems.userName ??= problem.code === 'auth.too_long' ? 'session.signIn.userNameTooLong' : 'session.signIn.userNameRequired';
    } else if (problem.field === 'password') {
      problems.password ??= problem.code === 'auth.too_long' ? 'session.signIn.passwordTooLong' : 'session.signIn.passwordRequired';
    }
  }
  return problems;
}

/**
 * The sign-in screen (task 116), shown instead of the interface while authentication is active and
 * nobody is signed in. A failure shows one message that never says which value was wrong; the
 * password is cleared after it and is never shown or kept anywhere else. After too many failures
 * the server asks to wait (task 121): the screen counts the wait down and the button stays off
 * until it is over.
 */
export function SignInScreen({ now = Date.now }: { readonly now?: () => number } = {}) {
  const i18n = useI18n();
  const { t } = i18n;
  const { signIn, ended } = useSession();
  const [userName, setUserName] = useState('');
  const [password, setPassword] = useState('');
  const [problems, setProblems] = useState<SignInProblems>({});
  const [failure, setFailure] = useState<{ readonly error: unknown } | null>(null);
  const [busy, setBusy] = useState(false);
  const [waitUntil, setWaitUntil] = useState<number | null>(null);
  const [, setTick] = useState(0);
  const userNameRef = useRef<HTMLInputElement>(null);
  const passwordRef = useRef<HTMLInputElement>(null);
  const mounted = useRef(true);
  const titleId = useId();

  const title = t('session.signIn.title');
  useEffect(() => {
    document.title = `${title} · ${PRODUCT_NAME}`;
  }, [title]);

  useEffect(() => {
    mounted.current = true;
    userNameRef.current?.focus();
    return () => {
      mounted.current = false;
    };
  }, []);

  useEffect(() => {
    if (waitUntil === null) return undefined;
    const timer = setInterval(() => {
      if (now() >= waitUntil) setWaitUntil(null);
      else setTick((tick) => tick + 1);
    }, 1000);
    return () => {
      clearInterval(timer);
    };
  }, [waitUntil, now]);

  const waitSeconds = waitUntil === null ? 0 : Math.max(0, Math.ceil((waitUntil - now()) / 1000));
  const waiting = waitSeconds > 0;

  function focusFirst(found: SignInProblems) {
    if (found.userName !== undefined) userNameRef.current?.focus();
    else passwordRef.current?.focus();
  }

  async function submit(event: SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy || waiting) return;
    const found = validateSignIn(userName, password);
    setProblems(found);
    setFailure(null);
    if (found.userName !== undefined || found.password !== undefined) {
      focusFirst(found);
      return;
    }
    setBusy(true);
    try {
      // On success the session state replaces this screen with the interface.
      await signIn({ userName, password });
    } catch (error) {
      if (!mounted.current) return;
      const fromServer = serverProblems(error);
      const wait = signInWaitSeconds(error);
      setPassword('');
      setProblems(fromServer);
      setFailure(wait === null ? { error } : null);
      setWaitUntil(wait === null ? null : now() + wait * 1000);
      setBusy(false);
      focusFirst(fromServer);
    }
  }

  return (
    <main className="session-screen">
      <div className="session-panel">
        <div className="session-brand">
          <span className="nav-icon accent-info">
            <Icon icon={SatelliteDish} />
          </span>
          <span className="brand-text">
            <span className="brand-name">{PRODUCT_NAME}</span>
            <span className="brand-subtitle">{t('layout.subtitle')}</span>
          </span>
        </div>
        <section className="card" aria-labelledby={titleId}>
          <div className="card-body session-form-body">
            <h1 id={titleId} className="session-title">
              {title}
            </h1>
            <p className="session-intro">{t('session.signIn.intro')}</p>
            {ended && failure === null && <Alert tone="attention">{t('session.signIn.ended')}</Alert>}
            {failure !== null && <Alert tone="error">{presentApiError(failure.error, i18n).message}</Alert>}
            {waiting && (
              <Alert tone="attention">
                <span role="timer">{t('session.signIn.wait', { count: waitSeconds })}</span>
              </Alert>
            )}
            <form
              className="session-form"
              noValidate
              aria-busy={busy}
              onSubmit={(event) => {
                void submit(event);
              }}
            >
              <Field
                label={t('session.signIn.userName')}
                required
                error={problems.userName === undefined ? undefined : t(problems.userName, { max: USER_NAME_MAX_LENGTH })}
              >
                {(control) => (
                  <Input
                    {...control}
                    ref={userNameRef}
                    name="username"
                    type="text"
                    autoComplete="username"
                    autoCapitalize="none"
                    autoCorrect="off"
                    spellCheck={false}
                    value={userName}
                    onChange={(event) => {
                      setUserName(event.target.value);
                    }}
                  />
                )}
              </Field>
              <Field
                label={t('session.signIn.password')}
                required
                error={problems.password === undefined ? undefined : t(problems.password, { max: PASSWORD_MAX_LENGTH })}
              >
                {(control) => (
                  <Input
                    {...control}
                    ref={passwordRef}
                    name="password"
                    type="password"
                    autoComplete="current-password"
                    value={password}
                    onChange={(event) => {
                      setPassword(event.target.value);
                    }}
                  />
                )}
              </Field>
              <Button type="submit" variant="primary" block disabled={busy || waiting}>
                <Icon icon={LogIn} />
                {busy ? t('session.signIn.submitting') : t('session.signIn.submit')}
              </Button>
            </form>
          </div>
        </section>
      </div>
    </main>
  );
}
