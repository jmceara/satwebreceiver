// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleUserRound, LogOut, MonitorX } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { presentApiError } from '../api/present';
import type { UserRole } from '../api/types';
import { useOptionalSession } from '../app/session';
import { Icon } from '../components/Icon';
import { useToast } from '../components/toastContext';
import type { TranslationKey } from '../i18n/catalog';
import { useI18n } from '../i18n/useI18n';

const ROLE_KEYS: Readonly<Record<UserRole, TranslationKey>> = {
  viewer: 'session.role.viewer',
  operator: 'session.role.operator',
  admin: 'session.role.admin',
};

/**
 * Account item of the menu footer (task 116): the signed-in user, the role, *Sign out* and (task
 * 118) *Sign out everywhere*, which ends every session of the user on every device. The name opens
 * the Account page (task 173: change of the own password). Nothing is
 * shown while nobody is signed in, which is always the case while authentication is not active.
 */
export function AccountItem({ collapsed }: { readonly collapsed: boolean }) {
  const i18n = useI18n();
  const { t } = i18n;
  const session = useOptionalSession();
  const toasts = useToast();
  const [busy, setBusy] = useState(false);
  if (session?.user == null) return null;

  const { user, signOut, signOutEverywhere } = session;
  const role = t(ROLE_KEYS[user.role]);
  const signOutLabel = t('session.account.signOut');
  const everywhereLabel = t('session.account.signOutEverywhere');
  const accountLabel = t('session.account.open');

  function run(action: () => Promise<void>, failed: 'session.account.signOutFailed' | 'session.account.signOutEverywhereFailed') {
    if (busy) return;
    setBusy(true);
    // On success the session state shows the sign-in screen and this item goes away with the menu.
    action().catch((error: unknown) => {
      setBusy(false);
      toasts.notify({ role: 'error', message: t(failed, { reason: presentApiError(error, i18n).message }) });
    });
  }

  return (
    <div className="account" role="group" aria-label={t('session.account.label')}>
      <Link
        to="/account"
        className="account-row account-link"
        title={collapsed ? `${user.name} · ${role} · ${accountLabel}` : accountLabel}
      >
        <span className="nav-icon accent-identity">
          <Icon icon={CircleUserRound} />
        </span>
        <span className="account-text hidden-in-collapsed">
          <span className="account-name">{user.name}</span>
          <span className="account-role">{role}</span>
        </span>
      </Link>
      <button
        type="button"
        className="nav-link sign-out"
        onClick={() => {
          run(signOut, 'session.account.signOutFailed');
        }}
        disabled={busy}
        title={collapsed ? signOutLabel : undefined}
      >
        <span className="nav-icon">
          <Icon icon={LogOut} />
        </span>
        <span className="nav-label">{signOutLabel}</span>
      </button>
      <button
        type="button"
        className="nav-link sign-out"
        onClick={() => {
          run(signOutEverywhere, 'session.account.signOutEverywhereFailed');
        }}
        disabled={busy}
        title={collapsed ? everywhereLabel : undefined}
      >
        <span className="nav-icon">
          <Icon icon={MonitorX} />
        </span>
        <span className="nav-label">{everywhereLabel}</span>
      </button>
    </div>
  );
}
