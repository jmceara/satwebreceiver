// SPDX-License-Identifier: GPL-3.0-or-later

import { Link, useLocation } from 'react-router';

import { useOptionalSession } from '../app/session';
import { Alert } from '../components/Alert';
import { useI18n } from '../i18n/useI18n';

/**
 * The notice shown on every page while the first-access flow is open (task 173, ADR-031): no
 * administrator exists, so anyone who can reach the station can use it. It points to the
 * Administration page, where the first administrator is created, and goes away once one exists.
 */
export function SetupBanner() {
  const { t } = useI18n();
  const session = useOptionalSession();
  const { pathname } = useLocation();
  if (session?.setup?.open !== true) return null;
  return (
    <div className="setup-banner">
      <Alert tone="attention" title={t('layout.setupBanner.title')}>
        <p>
          {t('layout.setupBanner.text')}{' '}
          {pathname !== '/administration' && (
            <Link to="/administration">{t('layout.setupBanner.action')}</Link>
          )}
        </p>
      </Alert>
    </div>
  );
}
