// SPDX-License-Identifier: GPL-3.0-or-later

import { useId, useRef, useState, type SyntheticEvent } from 'react';

import { presentApiError } from '../../api/present';
import type { NewUserRequest, UserRole, UserSummary } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PASSWORD_MAX, PASSWORD_MIN_LENGTH, serverFieldProblems, setPasswordProblems, userNameProblem } from './userRules';

export const ROLE_KEYS: Readonly<Record<UserRole, TranslationKey>> = {
  viewer: 'session.role.viewer',
  operator: 'session.role.operator',
  admin: 'session.role.admin',
};

export const ROLE_HELP_KEYS: Readonly<Record<UserRole, TranslationKey>> = {
  viewer: 'administration.roleHelp.viewer',
  operator: 'administration.roleHelp.operator',
  admin: 'administration.roleHelp.admin',
};

type Problems = Partial<Record<'userName' | 'password' | 'confirm', TranslationKey>>;

interface CreateUserDialogProps {
  readonly open: boolean;
  readonly roles: readonly UserRole[];
  readonly onClose: () => void;
  /** Creates the user; rejects with the error of the request. */
  readonly onCreate: (request: NewUserRequest) => Promise<void>;
}

/** The form of a new user: the administrator sets a first password and, by default, requires a change at the first sign-in. */
export function CreateUserDialog({ open, roles, onClose, onCreate }: CreateUserDialogProps) {
  return open ? <OpenCreateUserDialog roles={roles} onClose={onClose} onCreate={onCreate} /> : null;
}

function OpenCreateUserDialog({ roles, onClose, onCreate }: Omit<CreateUserDialogProps, 'open'>) {
  const i18n = useI18n();
  const { t } = i18n;
  const formId = useId();
  const [userName, setUserName] = useState('');
  const [role, setRole] = useState<UserRole>('viewer');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [mustChange, setMustChange] = useState(true);
  const [problems, setProblems] = useState<Problems>({});
  const [failure, setFailure] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const nameRef = useRef<HTMLInputElement>(null);
  const passwordRef = useRef<HTMLInputElement>(null);
  const confirmRef = useRef<HTMLInputElement>(null);

  function focusFirst(found: Problems) {
    if (found.userName !== undefined) nameRef.current?.focus();
    else if (found.password !== undefined) passwordRef.current?.focus();
    else confirmRef.current?.focus();
  }

  async function submit(event: SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found: Problems = { ...setPasswordProblems(userName, password, confirm) };
    const nameProblem = userNameProblem(userName);
    if (nameProblem !== undefined) found.userName = nameProblem;
    setProblems(found);
    setFailure(null);
    if (Object.keys(found).length > 0) {
      focusFirst(found);
      return;
    }
    setBusy(true);
    try {
      await onCreate({ userName, role, password, mustChangePassword: mustChange });
    } catch (error) {
      const fromServer = serverFieldProblems(error);
      setProblems({ ...(fromServer.userName === undefined ? {} : { userName: fromServer.userName }), ...(fromServer.password === undefined ? {} : { password: fromServer.password }) });
      setFailure(fromServer.userName === undefined && fromServer.password === undefined ? error : null);
      setBusy(false);
      focusFirst(fromServer);
    }
  }

  const text = (key: TranslationKey | undefined) =>
    key === undefined ? undefined : t(key, { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX });

  return (
    <Modal
      open
      title={t('administration.users.newTitle')}
      closeLabel={t('common.close')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" form={formId} variant="primary" disabled={busy}>
            {t('administration.users.create')}
          </Button>
        </>
      }
    >
      <form
        id={formId}
        className="session-form"
        noValidate
        onSubmit={(event) => {
          void submit(event);
        }}
      >
        {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
        <Field label={t('administration.userName.label')} required help={t('administration.userName.help')} error={text(problems.userName)}>
          {(control) => (
            <Input
              {...control}
              ref={nameRef}
              data-autofocus
              name="username"
              type="text"
              autoComplete="off"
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
        <Field label={t('administration.users.role')} help={t(ROLE_HELP_KEYS[role])}>
          {(control) => (
            <Select
              {...control}
              value={role}
              onChange={(event) => {
                const chosen = roles.find((candidate) => candidate === event.target.value);
                if (chosen !== undefined) setRole(chosen);
              }}
            >
              {roles.map((option) => (
                <option key={option} value={option}>
                  {t(ROLE_KEYS[option])}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field
          label={t('administration.users.initialPassword')}
          required
          help={t('password.rules', { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX })}
          error={text(problems.password)}
        >
          {(control) => (
            <Input
              {...control}
              ref={passwordRef}
              name="new-password"
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(event) => {
                setPassword(event.target.value);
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
        <Switch
          label={t('administration.users.mustChange')}
          help={t('administration.users.mustChangeHelp')}
          checked={mustChange}
          onChange={(event) => {
            setMustChange(event.target.checked);
          }}
        />
      </form>
    </Modal>
  );
}

interface ResetPasswordDialogProps {
  /** The user whose password is reset; `null` while the dialog is closed. */
  readonly user: UserSummary | null;
  readonly onClose: () => void;
  /** Resets the password; rejects with the error of the request. */
  readonly onReset: (user: UserSummary, password: string) => Promise<void>;
}

/** The form of a password reset: the administrator sets a temporary password, the user must replace it at the next sign-in. */
export function ResetPasswordDialog({ user, onClose, onReset }: ResetPasswordDialogProps) {
  return user === null ? null : <OpenResetPasswordDialog key={user.id} user={user} onClose={onClose} onReset={onReset} />;
}

function OpenResetPasswordDialog({ user, onClose, onReset }: Omit<ResetPasswordDialogProps, 'user'> & { readonly user: UserSummary }) {
  const i18n = useI18n();
  const { t } = i18n;
  const formId = useId();
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [problems, setProblems] = useState<Problems>({});
  const [failure, setFailure] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const passwordRef = useRef<HTMLInputElement>(null);
  const confirmRef = useRef<HTMLInputElement>(null);

  async function submit(event: SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found: Problems = setPasswordProblems(user.name, password, confirm);
    setProblems(found);
    setFailure(null);
    if (Object.keys(found).length > 0) {
      (found.password === undefined ? confirmRef : passwordRef).current?.focus();
      return;
    }
    setBusy(true);
    try {
      await onReset(user, password);
    } catch (error) {
      const fromServer = serverFieldProblems(error);
      setProblems(fromServer.password === undefined ? {} : { password: fromServer.password });
      setFailure(fromServer.password === undefined ? error : null);
      setBusy(false);
      passwordRef.current?.focus();
    }
  }

  const text = (key: TranslationKey | undefined) =>
    key === undefined ? undefined : t(key, { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX });

  return (
    <Modal
      open
      title={t('administration.users.resetTitle', { name: user.name })}
      closeLabel={t('common.close')}
      onClose={onClose}
      footer={
        <>
          <Button onClick={onClose} disabled={busy}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" form={formId} variant="primary" disabled={busy}>
            {t('administration.users.reset')}
          </Button>
        </>
      }
    >
      <form
        id={formId}
        className="session-form"
        noValidate
        onSubmit={(event) => {
          void submit(event);
        }}
      >
        <Alert tone="info">{t('administration.users.resetHelp', { name: user.name })}</Alert>
        {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
        <Field
          label={t('administration.users.temporaryPassword')}
          required
          help={t('password.rules', { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX })}
          error={text(problems.password)}
        >
          {(control) => (
            <Input
              {...control}
              ref={passwordRef}
              data-autofocus
              name="new-password"
              type="password"
              autoComplete="new-password"
              value={password}
              onChange={(event) => {
                setPassword(event.target.value);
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
      </form>
    </Modal>
  );
}
