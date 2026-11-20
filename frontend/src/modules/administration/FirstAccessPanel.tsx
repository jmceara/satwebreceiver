// SPDX-License-Identifier: GPL-3.0-or-later

import { ShieldCheck } from 'lucide-react';
import { useId, useRef, useState, type SyntheticEvent } from 'react';

import { presentApiError } from '../../api/present';
import { useSession } from '../../app/session';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PASSWORD_MAX, PASSWORD_MIN_LENGTH, serverFieldProblems, setPasswordProblems, userNameProblem } from './userRules';

type Problems = Partial<Record<'userName' | 'password' | 'confirm' | 'code', TranslationKey>>;

/**
 * First access (task 173): while no administrator exists the station is open to anyone who can
 * reach it, and this form creates the first one. From the station itself nothing else is needed;
 * from another computer the one-time setup code the server printed in its log at start-up is. On
 * success the new administrator is signed in and authentication is active.
 */
export function FirstAccessPanel() {
  const i18n = useI18n();
  const { t } = i18n;
  const { setup, setupAdministrator } = useSession();
  const [userName, setUserName] = useState('');
  const [password, setPassword] = useState('');
  const [confirm, setConfirm] = useState('');
  const [code, setCode] = useState('');
  const [problems, setProblems] = useState<Problems>({});
  const [failure, setFailure] = useState<unknown>(null);
  const [busy, setBusy] = useState(false);
  const refs = {
    userName: useRef<HTMLInputElement>(null),
    password: useRef<HTMLInputElement>(null),
    confirm: useRef<HTMLInputElement>(null),
    code: useRef<HTMLInputElement>(null),
  };
  const introId = useId();
  const codeRequired = setup?.codeRequired ?? true;

  function focusFirst(found: Problems) {
    for (const field of ['code', 'userName', 'password', 'confirm'] as const) {
      if (found[field] !== undefined) {
        refs[field].current?.focus();
        return;
      }
    }
  }

  async function submit(event: SyntheticEvent<HTMLFormElement>) {
    event.preventDefault();
    if (busy) return;
    const found: Problems = { ...setPasswordProblems(userName, password, confirm) };
    const nameProblem = userNameProblem(userName);
    if (nameProblem !== undefined) found.userName = nameProblem;
    if (codeRequired && code.trim() === '') found.code = 'administration.firstAccess.codeRequired';
    setProblems(found);
    setFailure(null);
    if (Object.keys(found).length > 0) {
      focusFirst(found);
      return;
    }
    setBusy(true);
    try {
      // On success the session state replaces this panel with the administration of the users.
      await setupAdministrator({ userName, password, setupCode: codeRequired ? code : undefined });
    } catch (error) {
      const fromServer = serverFieldProblems(error);
      setPassword('');
      setConfirm('');
      setProblems(fromServer);
      setFailure(Object.keys(fromServer).length > 0 ? null : error);
      setBusy(false);
      focusFirst(fromServer);
    }
  }

  const text = (key: TranslationKey | undefined) =>
    key === undefined ? undefined : t(key, { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX });

  return (
    <Card>
      <CardHeader title={t('administration.firstAccess.title')} subtitle={t('administration.firstAccess.subtitle')} />
      <CardBody>
        <div className="admin-form-body">
          <Alert tone="attention" title={t('administration.firstAccess.openTitle')}>
            {t('administration.firstAccess.openText')}
          </Alert>
          <p id={introId} className="session-intro">
            {codeRequired ? t('administration.firstAccess.introRemote') : t('administration.firstAccess.introLocal')}
          </p>
          {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
          <form
            className="session-form"
            noValidate
            aria-busy={busy}
            aria-describedby={introId}
            onSubmit={(event) => {
              void submit(event);
            }}
          >
            {codeRequired && (
              <Field
                label={t('administration.firstAccess.code')}
                required
                help={t('administration.firstAccess.codeHelp')}
                error={text(problems.code)}
              >
                {(control) => (
                  <Input
                    {...control}
                    ref={refs.code}
                    name="setup-code"
                    type="text"
                    autoComplete="off"
                    autoCapitalize="characters"
                    autoCorrect="off"
                    spellCheck={false}
                    value={code}
                    onChange={(event) => {
                      setCode(event.target.value);
                    }}
                  />
                )}
              </Field>
            )}
            <Field label={t('administration.userName.label')} required help={t('administration.userName.help')} error={text(problems.userName)}>
              {(control) => (
                <Input
                  {...control}
                  ref={refs.userName}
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
              label={t('password.label')}
              required
              help={t('password.rules', { min: PASSWORD_MIN_LENGTH, max: PASSWORD_MAX })}
              error={text(problems.password)}
            >
              {(control) => (
                <Input
                  {...control}
                  ref={refs.password}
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
                  ref={refs.confirm}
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
              <Icon icon={ShieldCheck} />
              {busy ? t('administration.firstAccess.submitting') : t('administration.firstAccess.submit')}
            </Button>
          </form>
        </div>
      </CardBody>
    </Card>
  );
}
