// SPDX-License-Identifier: GPL-3.0-or-later

import { Bell, BellRing } from 'lucide-react';
import { useEffect, useMemo } from 'react';
import { Link } from 'react-router';

import { api, socket } from '../api';
import { ALERTS_CHANGED_EVENT, highestSeverity, type AlertServices } from '../api/alerts';
import { useCan } from '../app/permissions';
import { Icon } from '../components/Icon';
import { cx } from '../components/cx';
import { useI18n } from '../i18n/useI18n';
import { useAlertFeed, useAlertHistory } from '../modules/alerts/useAlerts';

const APPLICATION_SERVICES: AlertServices = { api, socket };
/** Unacknowledged active alerts read for the indicator; more are counted but not all inspected for severity. */
const READ_LIMIT = 500;
const QUERY = { state: 'active', acknowledged: false, limit: READ_LIMIT } as const;

/**
 * The alert indicator of the top bar (task 316): how many active alerts wait for an acknowledgment
 * and the highest severity among them, kept current by `alerts.events`. It links to the alert list
 * and is not rendered without `alerts.view`.
 */
export function AlertIndicator({ services = APPLICATION_SERVICES }: { readonly services?: AlertServices }) {
  const allowed = useCan('alerts.view');
  if (!allowed) return null;
  return <Indicator services={services} />;
}

function Indicator({ services }: { readonly services: AlertServices }) {
  const { t, formatNumber } = useI18n();
  const history = useAlertHistory(services, QUERY);
  const { reload } = history;
  useAlertFeed(services, reload);
  useEffect(() => {
    // An acknowledgment made on the list is not a notice of the channel.
    window.addEventListener(ALERTS_CHANGED_EVENT, reload);
    return () => {
      window.removeEventListener(ALERTS_CHANGED_EVENT, reload);
    };
  }, [reload]);

  const data = history.data;
  const count = data?.total ?? 0;
  const severity = useMemo(() => highestSeverity(data?.items.map((alert) => alert.severity) ?? []), [data]);
  const unavailable = data === null && history.status === 'error';
  const label = unavailable
    ? t('alerts.indicator.unavailable')
    : severity === null
      ? t('alerts.indicator.none')
      : t('alerts.indicator.waiting', { count: formatNumber(count), severity: t(`alerts.severity.${severity}`) });
  return (
    <Link
      to="/alerts"
      className={cx('alert-indicator', severity ?? 'none', unavailable && 'unavailable')}
      title={label}
    >
      <Icon icon={severity === null ? Bell : BellRing} />
      {count > 0 && (
        <span className="alert-indicator-count" aria-hidden="true">
          {formatNumber(count)}
        </span>
      )}
      <span className="alert-indicator-text" role="status">
        {label}
      </span>
    </Link>
  );
}
