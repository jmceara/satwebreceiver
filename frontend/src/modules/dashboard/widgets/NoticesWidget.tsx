// SPDX-License-Identifier: GPL-3.0-or-later

import { BellOff } from 'lucide-react';
import { useCallback, useEffect } from 'react';
import { Link } from 'react-router';

import { ALERTS_CHANNEL, isAlertNotice, type AlertRecord } from '../../../api/alerts';
import { useRequest } from '../../../api/useRequest';
import { Badge, type Tone } from '../../../components/Badge';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { useWidgetServices } from './services';

/** Active alerts shown; the rest are counted. */
export const NOTICE_LIMIT = 6;

const TONES: Readonly<Record<AlertRecord['severity'], Tone>> = { information: 'info', warning: 'attention', critical: 'error' };

/** The alerts that are active now, last raised first, with the way to the page that holds the rest. */
export default function NoticesWidget() {
  const { t, formatDateTime, has } = useI18n();
  const { content } = useWidgetServices();
  const { api, socket } = content;
  const load = useCallback((signal: AbortSignal) => api.getAlerts({ state: 'active', limit: NOTICE_LIMIT }, { signal }), [api]);
  const request = useRequest(load);
  const { reload } = request;
  useEffect(
    () =>
      socket.subscribe(ALERTS_CHANNEL, isAlertNotice, {
        onEvent: () => {
          reload();
        },
      }),
    [socket, reload],
  );

  if (request.data === null) return request.status === 'error' ? <ErrorBlock error={request.error} onRetry={request.reload} /> : <LoadingIndicator />;
  const { items, total } = request.data;
  const link = <Link to="/alerts">{t('notices.open')}</Link>;
  if (items.length === 0) {
    return (
      <EmptyState icon={BellOff} title={t('notices.emptyTitle')}>
        {t('notices.emptyText')} {link}
      </EmptyState>
    );
  }
  return (
    <div className="notices">
      <ul className="notices-list" aria-label={t('notices.label')}>
        {items.map((alert) => {
          const key = `alerts.source.${alert.source.replaceAll('.', '_')}`;
          return (
            <li key={alert.id} className="notices-item">
              <Badge tone={TONES[alert.severity]}>{t(`alerts.severity.${alert.severity}`)}</Badge>
              <span className="notices-text">{has(key) ? t(key as TranslationKey) : alert.source}</span>
              <time className="notices-time" dateTime={alert.raised}>
                {formatDateTime(new Date(alert.raised), 'utc')}
              </time>
            </li>
          );
        })}
      </ul>
      <p className="notices-more">
        {total > items.length && <>{t('notices.more', { count: total - items.length })} </>}
        {link}
      </p>
    </div>
  );
}
