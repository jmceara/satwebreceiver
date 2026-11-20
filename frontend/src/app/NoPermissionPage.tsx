// SPDX-License-Identifier: GPL-3.0-or-later

import { Lock } from 'lucide-react';

import { Card } from '../components/Card';
import { CardBody } from '../components/CardBody';
import { EmptyState } from '../components/EmptyState';
import { useI18n } from '../i18n/useI18n';
import { PageHeader } from '../layout/PageHeader';
import type { ModuleEntry } from './modules';
import { usePermissions } from './permissions';

/**
 * The screen of a module opened directly (by its address) by a user without its permission. It
 * says so and renders nothing of the module, so no request of the module starts.
 */
export function NoPermissionPage({ module }: { readonly module: ModuleEntry }) {
  const { t } = useI18n();
  return (
    <>
      <PageHeader title={t(module.labelKey)} />
      <Card>
        <CardBody>
          <EmptyState icon={Lock} title={t('pages.noPermissionTitle')}>
            {t('pages.noPermission')}
          </EmptyState>
        </CardBody>
      </Card>
    </>
  );
}

/** Route guard: the module's screen when the user holds its permission, the *No permission* screen otherwise. */
export function PermissionGate({ module, children }: { readonly module: ModuleEntry; readonly children: React.ReactNode }) {
  const granted = usePermissions();
  if (module.permission !== null && !granted.has(module.permission)) {
    return <NoPermissionPage module={module} />;
  }
  return <>{children}</>;
}
