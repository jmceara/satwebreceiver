// SPDX-License-Identifier: GPL-3.0-or-later

import { Bell, BellOff, CircleAlert, TriangleAlert, X, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router';

import { ALERTS_CHANGED_EVENT, ALERTS_CHANNEL, isAlertNotice, type AlertRecord } from '../../../api/alerts';
import { presentApiError } from '../../../api/present';
import { useRequest } from '../../../api/useRequest';
import { useCan } from '../../../app/permissions';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { Icon } from '../../../components/Icon';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useToast } from '../../../components/toastContext';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import type { ModuleId } from '../../../shared/interfaceMode/registry';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { useNow, useShortTime } from './imageText';
import { useModulePath } from './moduleLinks';
import { useWidgetServices } from './services';

/** Alerts shown; the rest are counted. */
export const NOTICE_LIMIT = 3;

const ICONS: Readonly<Record<AlertRecord['severity'], LucideIcon>> = { information: Bell, warning: TriangleAlert, critical: CircleAlert };

/** Where to look for the cause of an alert, by the first part of its source. */
const PLACES: Readonly<Record<string, readonly [ModuleId, TranslationKey]>> = {
  signal: ['antenna-alignment', 'notices.link.antenna'],
  reception: ['reception-quality', 'notices.link.quality'],
  pipeline: ['pipeline-manager', 'notices.link.pipelines'],
  device: ['sdr-manager', 'notices.link.receivers'],
  products: ['latest-images', 'notices.link.images'],
  storage: ['retention-policies', 'notices.link.retention'],
  system: ['system-monitor', 'notices.link.system'],
  configuration: ['configuration', 'notices.link.configuration'],
};

/** The alerts that are active and that nobody acknowledged, last raised first, each with where to look; the cross acknowledges one. */
export default function NoticesWidget() {
  const i18n = useI18n();
  const { t, has } = i18n;
  const { content } = useWidgetServices();
  const { api, socket } = content;
  const canAcknowledge = useCan('alerts.acknowledge');
  const pathOf = useModulePath();
  const shortTime = useShortTime();
  const now = useNow();
  const toasts = useToast();
  const [busy, setBusy] = useState<string | null>(null);
  const load = useCallback((signal: AbortSignal) => api.getAlerts({ state: 'active', acknowledged: false, limit: NOTICE_LIMIT }, { signal }), [api]);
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

  async function acknowledge(id: string) {
    setBusy(id);
    try {
      await api.acknowledgeAlert(id);
      window.dispatchEvent(new Event(ALERTS_CHANGED_EVENT));
      reload();
    } catch (error) {
      toasts.notify({ role: 'error', message: presentApiError(error, i18n).message });
    } finally {
      setBusy(null);
    }
  }

  if (request.data === null) return request.status === 'error' ? <ErrorBlock error={request.error} onRetry={request.reload} /> : <LoadingIndicator />;
  const { items, total } = request.data;
  const head = (
    <WidgetHead place="extras">
      <Link className="widget-link" to="/alerts">
        {t('notices.open')}
      </Link>
    </WidgetHead>
  );
  if (items.length === 0) {
    return (
      <>
        {head}
        <EmptyState icon={BellOff} title={t('notices.emptyTitle')}>
          {t('notices.emptyText')}
        </EmptyState>
      </>
    );
  }
  return (
    <>
      {head}
      <ul className="notices" aria-label={t('notices.label')}>
        {items.map((alert) => {
          const key = `alerts.source.${alert.source.replaceAll('.', '_')}`;
          const title = has(key) ? t(key as TranslationKey) : alert.source;
          const place = PLACES[/^[a-z]+/.exec(alert.source)?.[0] ?? ''];
          const path = place === undefined ? null : pathOf(place[0]);
          return (
            <li key={alert.id} data-severity={alert.severity}>
              <Icon icon={ICONS[alert.severity]} />
              <div>
                <b>{title}</b>
                <p>
                  <span className="visually-hidden">{t(`alerts.severity.${alert.severity}`)}. </span>
                  {t('notices.since', { time: shortTime(alert.raised, now) })}
                  {alert.subjects.length > 0 && ` ${alert.subjects.slice(0, 2).join(', ')}.`}
                </p>
                {place !== undefined && path !== null && <Link to={path}>{t(place[1])}</Link>}
              </div>
              {canAcknowledge && (
                <button
                  type="button"
                  className="notices-dismiss"
                  aria-label={t('notices.acknowledge', { title })}
                  title={t('notices.acknowledge', { title })}
                  disabled={busy !== null}
                  onClick={() => {
                    void acknowledge(alert.id);
                  }}
                >
                  <Icon icon={X} />
                </button>
              )}
            </li>
          );
        })}
      </ul>
      {total > items.length && <p className="notices-more">{t('notices.more', { count: total - items.length })}</p>}
    </>
  );
}
