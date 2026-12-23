// SPDX-License-Identifier: GPL-3.0-or-later

import { BellOff, Check, FilterX } from 'lucide-react';
import { useCallback, useId, useMemo, useState } from 'react';

import { api, socket } from '../../api';
import {
  ALERT_SEVERITIES,
  ALERT_SOURCES,
  ALERT_STATES,
  ALERTS_CHANGED_EVENT,
  type AlertChannelServices,
  type AlertRecord,
  type AlertRuleServices,
  type AlertServices,
} from '../../api/alerts';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Pager } from '../../components/Pager';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { utcFromLocal } from '../logs/logsModel';
import { activeFilterCount, EMPTY_VIEW, isPending, PAGE_SIZE, queryOf, severityTone, sourceKey, stateTone, type AlertView } from './alertsModel';
import { ChannelsPanel } from './ChannelsPanel';
import { EmailPanel } from './EmailPanel';
import { NtfyPanel } from './NtfyPanel';
import { TelegramPanel } from './TelegramPanel';
import { RulesPanel } from './RulesPanel';
import { useAlertFeed, useAlertHistory } from './useAlerts';

const APPLICATION_SERVICES: AlertServices = { api, socket };

function SourceName({ source }: { readonly source: string }) {
  const { t } = useI18n();
  const key = sourceKey(source);
  return <>{key === null ? source : t(key)}</>;
}

function Filters({ view, onChange }: { readonly view: AlertView; readonly onChange: (view: AlertView) => void }) {
  const { t } = useI18n();
  const ids = useId();
  return (
    <div className="alerts-filters" role="group" aria-label={t('alerts.filters.label')}>
      <div className="alerts-filter">
        <label htmlFor={`${ids}-severity`}>{t('alerts.filters.severity')}</label>
        <Select
          id={`${ids}-severity`}
          value={view.severity}
          onChange={(event) => {
            const severity = ALERT_SEVERITIES.find((value) => value === event.target.value) ?? '';
            onChange({ ...view, severity });
          }}
        >
          <option value="">{t('alerts.filters.any')}</option>
          {ALERT_SEVERITIES.map((severity) => (
            <option key={severity} value={severity}>
              {t(`alerts.severity.${severity}`)}
            </option>
          ))}
        </Select>
      </div>
      <div className="alerts-filter">
        <label htmlFor={`${ids}-source`}>{t('alerts.filters.source')}</label>
        <Select
          id={`${ids}-source`}
          value={view.source}
          onChange={(event) => {
            onChange({ ...view, source: event.target.value });
          }}
        >
          <option value="">{t('alerts.filters.any')}</option>
          {ALERT_SOURCES.map((source) => (
            <option key={source} value={source}>
              {t(sourceKey(source) ?? 'alerts.filters.any')}
            </option>
          ))}
        </Select>
      </div>
      <div className="alerts-filter">
        <label htmlFor={`${ids}-state`}>{t('alerts.filters.state')}</label>
        <Select
          id={`${ids}-state`}
          value={view.state}
          onChange={(event) => {
            const state = ALERT_STATES.find((value) => value === event.target.value) ?? '';
            onChange({ ...view, state });
          }}
        >
          <option value="">{t('alerts.filters.any')}</option>
          {ALERT_STATES.map((state) => (
            <option key={state} value={state}>
              {t(`alerts.state.${state}`)}
            </option>
          ))}
        </Select>
      </div>
      <div className="alerts-filter">
        <label htmlFor={`${ids}-ack`}>{t('alerts.filters.acknowledgment')}</label>
        <Select
          id={`${ids}-ack`}
          value={view.acknowledged}
          onChange={(event) => {
            const value = event.target.value;
            onChange({ ...view, acknowledged: value === 'yes' || value === 'no' ? value : '' });
          }}
        >
          <option value="">{t('alerts.filters.any')}</option>
          <option value="no">{t('alerts.filters.waiting')}</option>
          <option value="yes">{t('alerts.filters.acknowledged')}</option>
        </Select>
      </div>
      <div className="alerts-filter">
        <label htmlFor={`${ids}-from`}>{t('alerts.filters.from')}</label>
        <Input
          id={`${ids}-from`}
          type="datetime-local"
          value={view.from}
          max={view.to === '' ? undefined : view.to}
          onChange={(event) => {
            onChange({ ...view, from: event.target.value });
          }}
        />
      </div>
      <div className="alerts-filter">
        <label htmlFor={`${ids}-to`}>{t('alerts.filters.to')}</label>
        <Input
          id={`${ids}-to`}
          type="datetime-local"
          value={view.to}
          min={view.from === '' ? undefined : view.from}
          onChange={(event) => {
            onChange({ ...view, to: event.target.value });
          }}
        />
      </div>
      <Button
        variant="ghost"
        size="small"
        disabled={activeFilterCount(view) === 0}
        onClick={() => {
          onChange(EMPTY_VIEW);
        }}
      >
        <Icon icon={FilterX} />
        {t('alerts.filters.clear')}
      </Button>
    </div>
  );
}

function Detail({ alert, canAcknowledge, busy, onAcknowledge }: { readonly alert: AlertRecord; readonly canAcknowledge: boolean; readonly busy: boolean; readonly onAcknowledge: (alert: AlertRecord) => void }) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const time = (value: string | null) => (value === null ? t('alerts.none') : formatDateTime(new Date(value), 'utc'));
  const shown = alert.subjects.join(', ');
  const hidden = Math.max(0, alert.subjectCount - alert.subjects.length);
  return (
    <section className="alerts-detail" aria-labelledby="alerts-detail-title">
      <h3 id="alerts-detail-title">{t('alerts.detail.title')}</h3>
      <dl>
        <dt>{t('alerts.col.source')}</dt>
        <dd><SourceName source={alert.source} /></dd>
        <dt>{t('alerts.detail.rule')}</dt>
        <dd>{alert.rule}</dd>
        <dt>{t('alerts.col.severity')}</dt>
        <dd>{t(`alerts.severity.${alert.severity}`)}</dd>
        <dt>{t('alerts.col.state')}</dt>
        <dd>{t(`alerts.state.${alert.state}`)}</dd>
        <dt>{t('alerts.detail.subjects')}</dt>
        <dd>
          {shown === '' ? t('alerts.none') : shown}
          {hidden > 0 && ` ${t('alerts.detail.moreSubjects', { count: formatNumber(hidden) })}`}
        </dd>
        <dt>{t('alerts.detail.threshold')}</dt>
        <dd>{alert.threshold === null ? t('alerts.none') : formatNumber(alert.threshold)}</dd>
        <dt>{t('alerts.detail.value')}</dt>
        <dd>{alert.value === null ? t('alerts.none') : formatNumber(alert.value)}</dd>
        <dt>{t('alerts.detail.occurrences')}</dt>
        <dd>{formatNumber(alert.occurrences)}</dd>
        <dt>{t('alerts.detail.since')}</dt>
        <dd>{time(alert.since)}</dd>
        <dt>{t('alerts.col.raised')}</dt>
        <dd>{time(alert.raised)}</dd>
        <dt>{t('alerts.detail.repeated')}</dt>
        <dd>{alert.repeated === null ? t('alerts.none') : t('alerts.detail.repeatedAt', { count: formatNumber(alert.repeats), time: time(alert.repeated) })}</dd>
        <dt>{t('alerts.detail.ended')}</dt>
        <dd>{time(alert.ended)}</dd>
        <dt>{t('alerts.col.acknowledgment')}</dt>
        <dd>
          {alert.acknowledged === null
            ? t('alerts.waiting')
            : t('alerts.acknowledgedBy', { user: alert.acknowledged.by, time: time(alert.acknowledged.at) })}
        </dd>
      </dl>
      {isPending(alert) && canAcknowledge && (
        <Button
          size="small"
          disabled={busy}
          onClick={() => {
            onAcknowledge(alert);
          }}
        >
          <Icon icon={Check} />
          {t('alerts.acknowledge')}
        </Button>
      )}
    </section>
  );
}

/**
 * Alerts (task 316): the alerts the station raised, with filters by severity, source, state,
 * acknowledgment and period, a detail, and the acknowledgment (`alerts.acknowledge`). New alerts
 * arrive over `alerts.events` without a reload. The rules (task 317) and the delivery channels (task 318) are edited below. Alerts only inform; nothing here acts on the station.
 */
export function AlertsPage({
  services = APPLICATION_SERVICES,
  ruleServices,
  channelServices,
}: {
  readonly services?: AlertServices;
  readonly ruleServices?: AlertRuleServices;
  readonly channelServices?: AlertChannelServices;
}) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const canAcknowledge = useCan('alerts.acknowledge');
  const canManage = useCan('alerts.manage');
  const [view, setView] = useState<AlertView>(EMPTY_VIEW);
  const [page, setPage] = useState(1);
  const [selected, setSelected] = useState<string | null>(null);
  const [busy, setBusy] = useState<string | null>(null);
  const [failed, setFailed] = useState(false);
  const from = utcFromLocal(view.from) ?? undefined;
  const to = utcFromLocal(view.to) ?? undefined;
  const query = useMemo(() => queryOf(view, page, from, to), [view, page, from, to]);
  const history = useAlertHistory(services, query);
  const { reload } = history;
  const feed = useAlertFeed(services, reload);
  const change = useCallback((next: AlertView) => {
    setPage(1);
    setView(next);
  }, []);

  const acknowledge = useCallback(
    (alert: AlertRecord) => {
      setBusy(alert.id);
      setFailed(false);
      services.api.acknowledgeAlert(alert.id).then(
        () => {
          setBusy(null);
          reload();
          window.dispatchEvent(new Event(ALERTS_CHANGED_EVENT));
        },
        () => {
          setBusy(null);
          setFailed(true);
        },
      );
    },
    [services.api, reload],
  );

  const total = history.data?.total ?? 0;
  const pageCount = Math.max(1, Math.ceil(total / PAGE_SIZE));
  const items = history.data?.items ?? [];
  const detail = items.find((alert) => alert.id === selected) ?? null;
  const time = (value: string) => formatDateTime(new Date(value), 'utc');
  return (
    <>
      <PageHeader title={t('modules.alerts')} subtitle={t('alerts.intro')} />
      <Card>
        <CardHeader title={t('alerts.list')} level={2} />
        <CardBody>
          <Filters view={view} onChange={change} />
          {feed.refused && <Alert tone="error" title={t('alerts.live.refusedTitle')}>{t('alerts.live.refusedText')}</Alert>}
          {feed.offline && <Alert tone="attention" title={t('alerts.live.offlineTitle')}>{t('alerts.live.offlineText')}</Alert>}
          {failed && <Alert tone="error" title={t('alerts.acknowledgeFailedTitle')}>{t('alerts.acknowledgeFailedText')}</Alert>}
          {history.status === 'error' && <ErrorBlock error={history.error} onRetry={reload} />}
          {history.status === 'loading' && history.data === null && <LoadingIndicator />}
          {history.data !== null && (
            <>
              <p className="alerts-count" aria-live="polite">
                {t('alerts.total', { count: total })}
              </p>
              {items.length === 0 ? (
                <EmptyState icon={BellOff} title={t('alerts.emptyTitle')}>
                  {t('alerts.emptyText')}
                </EmptyState>
              ) : (
                <>
                  <div className="alerts-table-wrap">
                    <table className="alerts-table">
                      <caption className="visually-hidden">{t('alerts.list')}</caption>
                      <thead>
                        <tr>
                          <th scope="col">{t('alerts.col.raised')}</th>
                          <th scope="col">{t('alerts.col.severity')}</th>
                          <th scope="col">{t('alerts.col.source')}</th>
                          <th scope="col">{t('alerts.col.subjects')}</th>
                          <th scope="col">{t('alerts.col.state')}</th>
                          <th scope="col">{t('alerts.col.acknowledgment')}</th>
                          <th scope="col">{t('alerts.col.actions')}</th>
                        </tr>
                      </thead>
                      <tbody>
                        {items.map((alert) => (
                          <tr key={alert.id}>
                            <td className="alerts-time"><time dateTime={alert.raised}>{time(alert.raised)}</time></td>
                            <td><Badge tone={severityTone(alert.severity)}>{t(`alerts.severity.${alert.severity}`)}</Badge></td>
                            <td><SourceName source={alert.source} /></td>
                            <td>
                              {alert.subjects.length === 0 ? t('alerts.none') : alert.subjects.join(', ')}
                              {alert.subjectCount > alert.subjects.length && ` ${t('alerts.detail.moreSubjects', { count: formatNumber(alert.subjectCount - alert.subjects.length) })}`}
                            </td>
                            <td><Badge tone={stateTone(alert.state)}>{t(`alerts.state.${alert.state}`)}</Badge></td>
                            <td>
                              {alert.acknowledged === null
                                ? t('alerts.waiting')
                                : t('alerts.acknowledgedBy', { user: alert.acknowledged.by, time: time(alert.acknowledged.at) })}
                            </td>
                            <td>
                              <div className="alerts-actions">
                                <Button
                                  variant="secondary"
                                  size="small"
                                  aria-pressed={selected === alert.id}
                                  onClick={() => {
                                    setSelected(selected === alert.id ? null : alert.id);
                                  }}
                                >
                                  {t('alerts.details')}
                                </Button>
                                {isPending(alert) && canAcknowledge && (
                                  <Button
                                    size="small"
                                    disabled={busy === alert.id}
                                    aria-label={t('alerts.acknowledgeAlert', { source: sourceKey(alert.source) === null ? alert.source : t(sourceKey(alert.source) ?? 'alerts.none') })}
                                    onClick={() => {
                                      acknowledge(alert);
                                    }}
                                  >
                                    <Icon icon={Check} />
                                    {t('alerts.acknowledge')}
                                  </Button>
                                )}
                              </div>
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                  </div>
                  <Pager page={page} pageCount={pageCount} onPage={setPage} />
                </>
              )}
              {detail !== null && (
                <Detail alert={detail} canAcknowledge={canAcknowledge} busy={busy === detail.id} onAcknowledge={acknowledge} />
              )}
            </>
          )}
        </CardBody>
      </Card>
      <RulesPanel {...(ruleServices === undefined ? {} : { services: ruleServices })} />
      {canManage && <ChannelsPanel {...(channelServices === undefined ? {} : { services: channelServices })} />}
      {canManage && <TelegramPanel {...(channelServices === undefined ? {} : { services: channelServices })} />}
      {canManage && <NtfyPanel {...(channelServices === undefined ? {} : { services: channelServices })} />}
      {canManage && <EmailPanel {...(channelServices === undefined ? {} : { services: channelServices })} />}
    </>
  );
}
