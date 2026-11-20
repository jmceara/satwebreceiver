// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleUserRound, LogOut } from 'lucide-react';
import { useState } from 'react';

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
 * Account item of the menu footer (task 116): the signed-in user, the role and *Sign out*. Nothing
 * is shown while nobody is signed in, which is always the case while authentication is not active.
 */
export function AccountItem({ collapsed }: { readonly collapsed: boolean }) {
  const i18n = useI18n();
  const { t } = i18n;
  const session = useOptionalSession();
  const toasts = useToast();
  const [busy, setBusy] = useState(false);
  if (session?.user == null) return null;

  const { user, signOut } = session;
  const role = t(ROLE_KEYS[user.role]);
  const signOutLabel = t('session.account.signOut');

  function onSignOut() {
    if (busy) return;
    setBusy(true);
    // On success the session state shows the sign-in screen and this item goes away with the menu.
    signOut().catch((error: unknown) => {
      setBusy(false);
      toasts.notify({ role: 'error', message: t('session.account.signOutFailed', { reason: presentApiError(error, i18n).message }) });
    });
  }

  return (
    <div className="account" role="group" aria-label={t('session.account.label')}>
      <div className="account-row" title={collapsed ? `${user.name} · ${role}` : undefined}>
        <span className="nav-icon accent-identity">
          <Icon icon={CircleUserRound} />
        </span>
        <span className="account-text hidden-in-collapsed">
          <span className="account-name">{user.name}</span>
          <span className="account-role">{role}</span>
        </span>
      </div>
      <button
        type="button"
        className="nav-link sign-out"
        onClick={onSignOut}
        disabled={busy}
        title={collapsed ? signOutLabel : undefined}
      >
        <span className="nav-icon">
          <Icon icon={LogOut} />
        </span>
        <span className="nav-label">{signOutLabel}</span>
      </button>
    </div>
  );
}
