// SPDX-License-Identifier: GPL-3.0-or-later

import { ShieldCheck, Users } from 'lucide-react';
import { useState } from 'react';

import { api as applicationApi } from '../../api';
import { useOptionalSession } from '../../app/session';
import { Alert } from '../../components/Alert';
import { TabPanel } from '../../components/TabPanel';
import { Tabs, type TabItem } from '../../components/Tabs';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { FirstAccessPanel } from './FirstAccessPanel';
import { SessionsPanel, type SessionsApi } from './SessionsPanel';
import { UsersPanel, type UsersApi } from './UsersPanel';

export type AdministrationApi = UsersApi & SessionsApi;

const ID_PREFIX = 'administration';

type TabId = 'users' | 'sessions';

/**
 * The Administration module (task 173): the first administrator while none exists, then the users
 * and roles and the active sessions. It is in the menu of administrators only (`administration.view`),
 * and every change asks `users.manage` of the server, which decides.
 */
export function AdministrationPage({ api = applicationApi }: { readonly api?: AdministrationApi }) {
  const { t } = useI18n();
  const session = useOptionalSession();
  const [selected, setSelected] = useState<TabId>('users');

  if (session?.setup?.open === true) {
    return (
      <>
        <PageHeader title={t('modules.administration')} subtitle={t('administration.intro')} />
        <FirstAccessPanel />
      </>
    );
  }

  const items: TabItem[] = [
    { id: 'users', label: t('administration.tabs.users'), icon: Users },
    { id: 'sessions', label: t('administration.tabs.sessions'), icon: ShieldCheck },
  ];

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

  return (
    <>
      <PageHeader title={t('modules.administration')} subtitle={t('administration.intro')} />
      <Tabs
        label={t('administration.tabsLabel')}
        idPrefix={ID_PREFIX}
        items={items}
        selected={selected}
        onSelect={(id) => {
          if (id === 'users' || id === 'sessions') setSelected(id);
        }}
      />
      <TabPanel idPrefix={ID_PREFIX} id="users" selected={selected === 'users'}>
        {selected === 'users' && <UsersPanel api={api} currentName={session?.user?.name ?? null} />}
      </TabPanel>
      <TabPanel idPrefix={ID_PREFIX} id="sessions" selected={selected === 'sessions'}>
        {selected === 'sessions' && <SessionsPanel api={api} />}
      </TabPanel>
    </>
  );
}
