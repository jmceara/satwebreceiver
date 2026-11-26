// SPDX-License-Identifier: GPL-3.0-or-later

import { Link, useInRouterContext } from 'react-router';

import { useI18n } from '../../i18n/useI18n';

/**
 * What stands in Configuration → Storage where the retention policy editor was (task 339, ADR-038
 * decision 8): the policies are edited in the Retention Policies screen.
 */
export function RetentionMoved() {
  const { t } = useI18n();
  // The page is always inside the router of the application; a plain address serves where it is shown alone.
  const routed = useInRouterContext();
  return (
    <section className="retention receivers-moved" aria-labelledby="retention-moved-title">
      <h3 id="retention-moved-title" className="sdr-heading">
        {t('retention.title')}
      </h3>
      <p>
        {t('retentionPolicies.moved')}{' '}
        {routed ? (
          <Link to="/retention-policies">{t('retentionPolicies.movedLink')}</Link>
        ) : (
          <a href="/retention-policies">{t('retentionPolicies.movedLink')}</a>
        )}
      </p>
    </section>
  );
}
