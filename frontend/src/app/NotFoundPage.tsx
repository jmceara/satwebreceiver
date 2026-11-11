// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { Card } from '../components/Card';
import { CardBody } from '../components/CardBody';
import { useI18n } from '../i18n/useI18n';
import { PageHeader } from '../layout/PageHeader';

/** Shown inside the shell for a path that is not in the registry. */
export function NotFoundPage() {
  const { t } = useI18n();
  return (
    <>
      <PageHeader title={t('pages.notFoundTitle')} />
      <Card>
        <CardBody>
          <p>{t('pages.notFoundText')}</p>
          <p>
            <Link to="/">{t('modules.dashboard')}</Link>
          </p>
        </CardBody>
      </Card>
    </>
  );
}
