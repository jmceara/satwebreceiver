// SPDX-License-Identifier: GPL-3.0-or-later

import { Badge } from '../components/Badge';
import { Card } from '../components/Card';
import { CardBody } from '../components/CardBody';
import { useI18n } from '../i18n/useI18n';
import { PageHeader } from '../layout/PageHeader';
import type { ModuleEntry } from './modules';

/**
 * Screen of a module that is not delivered yet. It states the state as text and simulates nothing:
 * no fields, charts or sample data. Task 026 replaces it with the empty state component.
 */
export function ModulePage({ module }: { readonly module: ModuleEntry }) {
  const { t } = useI18n();
  return (
    <>
      <PageHeader title={t(module.labelKey)} />
      <Card>
        <CardBody>
          <p>
            <Badge>{t(`states.${module.state}`)}</Badge>
          </p>
          <p>{t('pages.notAvailable')}</p>
        </CardBody>
      </Card>
    </>
  );
}
