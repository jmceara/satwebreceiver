// SPDX-License-Identifier: GPL-3.0-or-later

import { api as applicationApi } from '../../api';
import { useOptionalSession } from '../../app/session';
import { Alert } from '../../components/Alert';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { FirstAccessPanel } from './FirstAccessPanel';
import type { SessionsApi } from './UserSessions';
import { UsersScreen, type UsersApi } from './UsersScreen';

export type AdministrationApi = UsersApi & SessionsApi;

/**
 * The Administration module (task 173): the first administrator while none exists, then the users
 * with their roles and active sessions, as a collection screen since task 333
 * (`/administration/<user>/<section>`). It is in the menu of administrators only (`administration.view`),
 * and every change asks `users.manage` of the server, which decides.
 */
export function AdministrationPage({ api = applicationApi }: { readonly api?: AdministrationApi }) {
  const { t } = useI18n();
  const session = useOptionalSession();

  if (session?.setup?.open === true) {
    return (
      <>
        <PageHeader title={t('modules.administration')} subtitle={t('administration.intro')} />
        <FirstAccessPanel />
      </>
    );
  }

  // Authentication is not active and the first-access flow is not open: the station has no
  // credential store to administer (it could not be opened, or the service did not start).
  if (session !== null && !session.authenticationActive) {
    return (
      <>
        <PageHeader title={t('modules.administration')} subtitle={t('administration.intro')} />
        <Alert tone="error" title={t('administration.unavailableTitle')}>
          {t('administration.unavailableText')}
        </Alert>
      </>
    );
  }

  return <UsersScreen api={api} currentName={session?.user?.name ?? null} />;
}
