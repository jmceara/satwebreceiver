// SPDX-License-Identifier: GPL-3.0-or-later

import { LogOut, MonitorX, UserRound } from 'lucide-react';
import { useState } from 'react';
import { Link } from 'react-router';

import { presentApiError } from '../../api/present';
import type { UserRole } from '../../api/types';
import { ChangePasswordForm } from '../../app/ChangePasswordForm';
import { useOptionalSession } from '../../app/session';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { Icon } from '../../components/Icon';
import { useToast } from '../../components/toastContext';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';

const ROLE_KEYS: Readonly<Record<UserRole, TranslationKey>> = {
  viewer: 'session.role.viewer',
  operator: 'session.role.operator',
  admin: 'session.role.admin',
};

/**
 * The Account page (task 173), open to every signed-in user: who they are, the change of their own
 * password, and the sign-out of this device or of every device. While authentication is not active
 * there is no account, and the page says so and points to the first-access flow.
 */
export function AccountPage() {
  const i18n = useI18n();
  const { t } = i18n;
  const session = useOptionalSession();
  const toasts = useToast();
  const [busy, setBusy] = useState(false);
  const header = <PageHeader title={t('pages.accountTitle')} subtitle={t('account.intro')} />;

  if (session?.user == null) {
    return (
      <>
        {header}
        <Card>
          <CardBody>
            <EmptyState
              icon={UserRound}
              title={t('account.noneTitle')}
              action={
                session?.setup?.open === true ? (
                  <Link className="button button-primary" to="/administration">
                    {t('account.secure')}
                  </Link>
                ) : undefined
              }
            >
              {t('account.noneText')}
            </EmptyState>
          </CardBody>
        </Card>
      </>
    );
  }

  const { user, signOut, signOutEverywhere } = session;

  function run(action: () => Promise<void>, failed: 'session.account.signOutFailed' | 'session.account.signOutEverywhereFailed') {
    if (busy) return;
    setBusy(true);
    action().catch((error: unknown) => {
      setBusy(false);
      toasts.notify({ role: 'error', message: t(failed, { reason: presentApiError(error, i18n).message }) });
    });
  }

  return (
    <>
      {header}
      <div className="admin-columns">
        <Card>
          <CardHeader title={t('account.yourAccount')} />
          <CardBody>
            <dl className="admin-facts">
              <dt>{t('account.userName')}</dt>
              <dd>{user.name}</dd>
              <dt>{t('account.role')}</dt>
              <dd>{t(ROLE_KEYS[user.role])}</dd>
            </dl>
            <div className="admin-actions">
              <Button
                disabled={busy}
                onClick={() => {
                  run(signOut, 'session.account.signOutFailed');
                }}
              >
                <Icon icon={LogOut} />
                {t('session.account.signOut')}
              </Button>
              <Button
                disabled={busy}
                onClick={() => {
                  run(signOutEverywhere, 'session.account.signOutEverywhereFailed');
                }}
              >
                <Icon icon={MonitorX} />
                {t('session.account.signOutEverywhere')}
              </Button>
            </div>
            <p className="field-help">{t('account.signOutEverywhereHelp')}</p>
          </CardBody>
        </Card>
        <Card>
          <CardHeader title={t('account.changePassword')} subtitle={t('account.changePasswordHelp')} />
          <CardBody>
            <ChangePasswordForm
              userName={user.name}
              onChanged={() => {
                toasts.notify({ role: 'success', message: t('account.passwordChanged') });
              }}
            />
          </CardBody>
        </Card>
      </div>
    </>
  );
}
