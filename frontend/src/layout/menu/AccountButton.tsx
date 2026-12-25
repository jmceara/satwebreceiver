// SPDX-License-Identifier: GPL-3.0-or-later

import { LogOut, MonitorX, Moon, Sun, UserRound } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';
import { Link } from 'react-router';

import { api } from '../../api';
import { presentApiError } from '../../api/present';
import { useOptionalSession } from '../../app/session';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { useToast } from '../../components/toastContext';
import { isLanguage, LANGUAGE_NAMES, LANGUAGES } from '../../i18n/language';
import { useI18n } from '../../i18n/useI18n';
import { useThemeSwitch } from '../useThemeSwitch';
import { VersionLink } from '../VersionLink';
import { useMenu } from './menuContext';
import { ModeSwitch } from './ModeSwitch';
import { Popover } from './Popover';

/** The version of the program, with the build number once the station told it. */
function useVersion(): string {
  const [build, setBuild] = useState<number | null>(null);
  useEffect(() => {
    const controller = new AbortController();
    api
      .getSystemInfo({ signal: controller.signal })
      .then((info) => {
        setBuild(info.build.number);
      })
      .catch(() => undefined);
    return () => {
      controller.abort();
    };
  }, []);
  return build === null ? __APP_VERSION__ : `${__APP_VERSION__}.${String(build)}`;
}

/** Who is signed in, at the foot of the menu. It opens the account page, the language, the theme and both ways to sign out. */
export function AccountButton() {
  const i18n = useI18n();
  const { t, language, setLanguage } = i18n;
  const { variant } = useMenu();
  const session = useOptionalSession();
  const toasts = useToast();
  const [open, setOpen] = useState(false);
  const [busy, setBusy] = useState(false);
  const button = useRef<HTMLButtonElement>(null);
  const languageId = useId();
  const version = t('layout.version', { version: useVersion() });
  const theme = useThemeSwitch();
  const user = session?.user ?? null;
  const name = user?.name ?? t('menu.nobody');
  const role = user === null ? version : t(`session.role.${user.role}`);

  function leave(action: () => Promise<void>, failed: 'session.account.signOutFailed' | 'session.account.signOutEverywhereFailed') {
    setBusy(true);
    action().catch((error: unknown) => {
      setBusy(false);
      toasts.notify({ role: 'error', message: t(failed, { reason: presentApiError(error, i18n).message }) });
    });
  }

  return (
    <>
      <button
        ref={button}
        type="button"
        className="menu-user"
        aria-expanded={open}
        onClick={() => {
          setOpen(!open);
        }}
      >
        <span className="menu-avatar" aria-hidden="true">
          {user === null ? <Icon icon={UserRound} /> : name.slice(0, 1).toUpperCase()}
        </span>
        <span className="menu-user-text">
          <b>{name}</b>
          <small>{role}</small>
        </span>
      </button>
      {open && (
        <Popover
          anchor={button}
          label={t('session.account.label')}
          onClose={() => {
            setOpen(false);
          }}
        >
          <h2>{name}</h2>
          <p className="menu-popover-note">
            {user !== null && `${role}. `}
            <VersionLink version={version} />
          </p>
          <div className="menu-popover-actions">
            {variant.sections.mode === 'account' && <ModeSwitch hint />}
            <label className="menu-language" htmlFor={languageId}>
              {t('layout.language')}
              <select
                id={languageId}
                className="input"
                value={language}
                onChange={(event) => {
                  if (isLanguage(event.target.value)) setLanguage(event.target.value);
                }}
              >
                {LANGUAGES.map((option) => (
                  <option key={option} value={option} lang={option}>
                    {LANGUAGE_NAMES[option]}
                  </option>
                ))}
              </select>
            </label>
            {user !== null && (
              <Link className="button button-secondary" to="/account">
                <Icon icon={UserRound} />
                {t('session.account.open')}
              </Link>
            )}
            <Button onClick={theme.toggle}>
              <Icon icon={theme.dark ? Sun : Moon} />
              {theme.label}
            </Button>
            {user !== null && session !== null && (
              <>
                <Button
                  disabled={busy}
                  onClick={() => {
                    leave(session.signOut, 'session.account.signOutFailed');
                  }}
                >
                  <Icon icon={LogOut} />
                  {t('session.account.signOut')}
                </Button>
                <Button
                  disabled={busy}
                  onClick={() => {
                    leave(session.signOutEverywhere, 'session.account.signOutEverywhereFailed');
                  }}
                >
                  <Icon icon={MonitorX} />
                  {t('session.account.signOutEverywhere')}
                </Button>
              </>
            )}
          </div>
        </Popover>
      )}
    </>
  );
}
