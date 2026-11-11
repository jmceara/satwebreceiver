// SPDX-License-Identifier: GPL-3.0-or-later

import type { StandardStateName } from '../api/types';
import { Card } from '../components/Card';
import { CardBody } from '../components/CardBody';
import { EmptyState } from '../components/EmptyState';
import { StateBadge } from '../components/StateBadge';
import { useI18n } from '../i18n/useI18n';
import { PageHeader } from '../layout/PageHeader';
import type { ModuleEntry, ModuleState } from './modules';

/** The standard state name of each registry state. */
const STATE_NAMES: Record<ModuleState, StandardStateName> = {
  available: 'Available',
  running: 'Running',
  stopped: 'Stopped',
  initializing: 'Initializing',
  warning: 'Warning',
  error: 'Error',
  notImplemented: 'Not Implemented',
  unsupported: 'Unsupported',
};

/**
 * Screen of a module that is not delivered yet: the empty state with the module icon, the standard
 * state badge and one sentence. It simulates nothing: no fields, charts or sample data.
 */
export function ModulePage({ module }: { readonly module: ModuleEntry }) {
  const { t } = useI18n();
  const name = STATE_NAMES[module.state];
  // The registry has no reason for a state: a module in `Warning` or `Error` can only say that it is unavailable.
  const badge =
    name === 'Warning' || name === 'Error' ? (
      <StateBadge state={name} reason={t('pages.notAvailable')} />
    ) : (
      <StateBadge state={name} />
    );
  return (
    <>
      <PageHeader title={t(module.labelKey)} />
      <Card>
        <CardBody>
          <EmptyState icon={module.icon} title={t(module.labelKey)} badge={badge}>
            {t('pages.notAvailable')}
          </EmptyState>
        </CardBody>
      </Card>
    </>
  );
}
