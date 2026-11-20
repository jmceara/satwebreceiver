// SPDX-License-Identifier: GPL-3.0-or-later

import { KeyRound } from 'lucide-react';
import { useEffect, useRef, useState, type SyntheticEvent } from 'react';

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

/** Shortest password the server accepts, in characters (Unicode code points). */
export const PASSWORD_MIN_LENGTH = 12;
/** Longest password the server accepts, in characters (Unicode code points). */
export const PASSWORD_MAX = 128;

type PasswordField = 'current' | 'next' | 'confirm';
/** The problem of each field, as a catalog key. */
export type PasswordProblems = Partial<Record<PasswordField, TranslationKey>>;

const characters = (text: string) => Array.from(text).length;

/**
 * The checks the server also makes on a new password (12 to 128 characters, not the user name) and
 * that both entries agree. The password is never trimmed or shortened.
 */
export function validateNewPassword(userName: string, value: string, confirmation: string): PasswordProblems {
  const problems: PasswordProblems = {};
  const count = characters(value);
  if (value === '') problems.next = 'password.required';
  else if (count < PASSWORD_MIN_LENGTH) problems.next = 'password.tooShort';
  else if (count > PASSWORD_MAX) problems.next = 'password.tooLong';
  else if (value.toLowerCase() === userName.toLowerCase()) problems.next = 'password.sameAsUserName';
  else if (confirmation !== value) problems.confirm = 'password.mismatch';
  return problems;
}

/** The field problems of an answer, in the words of the interface. */
function serverProblems(error: unknown): PasswordProblems {
  if (!isApiClientError(error)) return {};
  const problems: PasswordProblems = {};
  for (const problem of error.fields) {
    if (problem.field === 'currentPassword') {
      problems.current ??= problem.code === 'auth.current_password_incorrect' ? 'password.currentIncorrect' : 'password.currentRequired';
    } else if (problem.field === 'newPassword') {
      problems.next ??=
        problem.code === 'auth.password_too_short'
          ? 'password.tooShort'
          : problem.code === 'auth.password_too_long'
            ? 'password.tooLong'
            : problem.code === 'auth.password_same_as_user_name'
              ? 'password.sameAsUserName'
              : 'password.required';
    }
  }
  return problems;
}

interface ChangePasswordFormProps {
  /** The user name, so the form can refuse a password equal to it before asking the server. */
  readonly userName: string;
  /** Called once the password changed. */
  readonly onChanged?: (() => void) | undefined;
  /** Moves focus to the first field when the form appears. */
  readonly autoFocus?: boolean | undefined;
}

/**
 * The form that changes the password of the signed-in user (task 173): the current password, the new
 * one twice. On success the server renews the session, so the user stays signed in; the fields are
 * cleared and nothing is kept.
 */
export function ChangePasswordForm({ userName, onChanged, autoFocus = false }: ChangePasswordFormProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const { changePassword } = useSession();
  const [current, setCurrent] = useState('');
  const [next, setNext] = useState('');
  const [confirm, setConfirm] = useState('');
  const [problems, setProblems] = useState<PasswordProblems>({});
  const [failure, setFailure] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const currentRef = useRef<HTMLInputElement>(null);
  const nextRef = useRef<HTMLInputElement>(null);
  const confirmRef = useRef<HTMLInputElement>(null);
  const mounted = useRef(true);

  useEffect(() => {
    mounted.current = true;
    if (autoFocus) currentRef.current?.focus();
    return () => {
      mounted.current = false;
    };
  }, [autoFocus]);

  function focusFirst(found: PasswordProblems) {
    if (found.current !== undefined) currentRef.current?.focus();
    else if (found.next !== undefined) nextRef.current?.focus();
    else confirmRef.current?.focus();
  }

  async function submit(event: SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found = validateNewPassword(userName, next, confirm);
    if (current === '') found.current = 'password.currentRequired';
    setProblems(found);
    setFailure(null);
    if (Object.keys(found).length > 0) {
      focusFirst(found);
      return;
    }
    setBusy(true);
    try {
      await changePassword({ currentPassword: current, newPassword: next });
      if (!mounted.current) return;
      setCurrent('');
      setNext('');
      setConfirm('');
      setBusy(false);
      onChanged?.();
    } catch (error) {
      if (!mounted.current) return;
      const fromServer = serverProblems(error);
      setCurrent('');
      setProblems(fromServer);
      // A problem of a field is shown at the field; anything else (a lost session, a busy server) above the form.
      setFailure(Object.keys(fromServer).length > 0 ? null : error);
      setBusy(false);
      focusFirst(Object.keys(fromServer).length > 0 ? fromServer : { current: 'password.required' });
    }
  }

  const text = (key: TranslationKey | undefined) =>
    key === undefined ? undefined : t(key, { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX });

  return (
    <form
      className="session-form"
      noValidate
      aria-busy={busy}
      onSubmit={(event) => {
        void submit(event);
      }}
    >
      {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
      {/* The user name for password managers; the form never shows it as a field. */}
      <input type="text" name="username" value={userName} autoComplete="username" readOnly hidden />
      <Field label={t('password.current')} required error={text(problems.current)}>
        {(control) => (
          <Input
            {...control}
            ref={currentRef}
            name="current-password"
            type="password"
            autoComplete="current-password"
            value={current}
            onChange={(event) => {
              setCurrent(event.target.value);
            }}
          />
        )}
      </Field>
      <Field label={t('password.new')} required help={t('password.rules', { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX })} error={text(problems.next)}>
        {(control) => (
          <Input
            {...control}
            ref={nextRef}
            name="new-password"
            type="password"
            autoComplete="new-password"
            value={next}
            onChange={(event) => {
              setNext(event.target.value);
            }}
          />
        )}
      </Field>
      <Field label={t('password.confirm')} required error={text(problems.confirm)}>
        {(control) => (
          <Input
            {...control}
            ref={confirmRef}
            name="confirm-password"
            type="password"
            autoComplete="new-password"
            value={confirm}
            onChange={(event) => {
              setConfirm(event.target.value);
            }}
          />
        )}
      </Field>
      <Button type="submit" variant="primary" disabled={busy}>
        <Icon icon={KeyRound} />
        {busy ? t('password.submitting') : t('password.submit')}
      </Button>
    </form>
  );
}
