// SPDX-License-Identifier: GPL-3.0-or-later

import { LogOut, SatelliteDish } from 'lucide-react';
import { useEffect, useId, useState } from 'react';

import { presentApiError } from '../api/present';
import { Alert } from '../components/Alert';
import { Button } from '../components/Button';
import { Icon } from '../components/Icon';
import { useI18n } from '../i18n/useI18n';
import { ChangePasswordForm } from './ChangePasswordForm';
import { useSession } from './session';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

/**
 * The screen a user sees, instead of the interface, after signing in with a password an
 * administrator set or reset (task 173): they choose their own before anything else. The server
 * refuses every other request until then, so no module is rendered behind it. *Sign out* leaves.
 */
export function PasswordChangeScreen() {
  const i18n = useI18n();
  const { t } = i18n;
  const { user, signOut } = useSession();
  const [signOutFailure, setSignOutFailure] = useState<unknown>(null);
  const titleId = useId();
  const title = t('session.passwordChange.title');

  useEffect(() => {
    document.title = `${title} · ${PRODUCT_NAME}`;
  }, [title]);

  if (user === null) return null;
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
            <p className="session-intro">{t('session.passwordChange.intro', { name: user.name })}</p>
            {signOutFailure !== null && (
              <Alert tone="error">
                {t('session.account.signOutFailed', { reason: presentApiError(signOutFailure, i18n).message })}
              </Alert>
            )}
            <ChangePasswordForm userName={user.name} autoFocus />
            <Button
              onClick={() => {
                setSignOutFailure(null);
                signOut().catch((error: unknown) => {
                  setSignOutFailure(error);
                });
              }}
            >
              <Icon icon={LogOut} />
              {t('session.account.signOut')}
            </Button>
          </div>
        </section>
      </div>
    </main>
  );
}
