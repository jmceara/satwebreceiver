// SPDX-License-Identifier: GPL-3.0-or-later

import { ScrollText } from 'lucide-react';
import { useCallback, useEffect, useMemo } from 'react';

import { ALERTS_CHANNEL, isAlertNotice, type AlertRecord } from '../../../api/alerts';
import type { Reception } from '../../../api/types';
import { useRequest } from '../../../api/useRequest';
import { useCan } from '../../../app/permissions';
import { Badge, type Tone } from '../../../components/Badge';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useWidgetServices } from './services';

export type EventLevel = 'information' | 'warning' | 'error';

/** One line of the log: an alert, a reception, or an image, from the station's own records. */
export interface LogEntry {
  readonly id: string;
  readonly time: string;
  readonly level: EventLevel;
  readonly kind: 'alert' | 'reception';
  readonly text: string;
}

/** Lines of each source, and in all. */
export const SOURCE_LIMIT = 30;
export const SHOWN_LIMIT = 40;

const LEVEL_RANK: Readonly<Record<EventLevel, number>> = { information: 0, warning: 1, error: 2 };
const TONES: Readonly<Record<EventLevel, Tone | undefined>> = { information: 'info', warning: 'attention', error: 'error' };

/** Whether an entry passes the level filter: `warning` shows warnings and errors, `error` only errors. */
export function passes(level: EventLevel, filter: string): boolean {
  if (filter === 'warning') return LEVEL_RANK[level] >= 1;
  if (filter === 'error') return LEVEL_RANK[level] >= 2;
  return true;
}

export function levelOfAlert(alert: Pick<AlertRecord, 'severity'>): EventLevel {
  return alert.severity === 'critical' ? 'error' : alert.severity === 'warning' ? 'warning' : 'information';
}

export function levelOfReception(reception: Pick<Reception, 'endReason'>): EventLevel {
  return reception.endReason === 'error' ? 'error' : reception.endReason === 'interrupted' ? 'warning' : 'information';
}

/** Newest first, every source together. */
export function mergeEntries(lists: readonly (readonly LogEntry[])[]): readonly LogEntry[] {
  return lists.flat().sort((a, b) => Date.parse(b.time) - Date.parse(a.time));
}

function useAlertEntries(enabled: boolean) {
  const { content } = useWidgetServices();
  const { api, socket } = content;
  const load = useCallback((signal: AbortSignal) => (enabled ? api.getAlerts({ limit: SOURCE_LIMIT }, { signal }) : Promise.resolve(null)), [api, enabled]);
  const request = useRequest(load);
  const { reload } = request;
  useEffect(() => {
    if (!enabled) return undefined;
    return socket.subscribe(ALERTS_CHANNEL, isAlertNotice, {
      onEvent: () => {
        reload();
      },
    });
  }, [socket, enabled, reload]);
  return request;
}

function useReceptionEntries(enabled: boolean) {
  const { content } = useWidgetServices();
  const { api } = content;
  const load = useCallback(
    (signal: AbortSignal) => (enabled ? api.getReceptions({ limit: SOURCE_LIMIT, offset: 0, order: 'desc' }, { signal }) : Promise.resolve(null)),
    [api, enabled],
  );
  return useRequest(load);
}

/**
 * The event log (task 409): the alerts and the receptions the station recorded, newest first, filtered by level. Each source is
 * read only when the person may see it; a log with nothing in it says so.
 */
export default function EventLogWidget({ options }: WidgetProps) {
  const { t, formatDateTime } = useI18n();
  const canAlerts = useCan('alerts.view');
  const canReceptions = useCan('receptions.view');
  const alerts = useAlertEntries(canAlerts);
  const receptions = useReceptionEntries(canReceptions);
  const filter = String(options['level'] ?? 'all');

  const entries = useMemo<readonly LogEntry[]>(() => {
    const fromAlerts: LogEntry[] = (alerts.data?.items ?? []).map((alert) => ({
      id: `alert-${alert.id}`,
      time: alert.raised,
      level: levelOfAlert(alert),
      kind: 'alert',
      text: t('eventLog.alert', { source: alert.source, state: t(`eventLog.state.${alert.state}`) }),
    }));
    const fromReceptions: LogEntry[] = (receptions.data?.items ?? []).map((reception) => ({
      id: `reception-${reception.id}`,
      time: reception.startedAt,
      level: levelOfReception(reception),
      kind: 'reception',
      text: reception.inProgress
        ? t('eventLog.receptionOpen', { satellite: reception.satellite ?? reception.pipeline })
        : t(`eventLog.receptionEnd.${reception.endReason ?? 'stopped'}`, { satellite: reception.satellite ?? reception.pipeline }),
    }));
    return mergeEntries([fromAlerts, fromReceptions]).filter((entry) => passes(entry.level, filter)).slice(0, SHOWN_LIMIT);
  }, [alerts.data, receptions.data, filter, t]);

  if (!canAlerts && !canReceptions) {
    return (
      <EmptyState icon={ScrollText} title={t('eventLog.noAccessTitle')}>
        {t('eventLog.noAccessText')}
      </EmptyState>
    );
  }
  const waiting = (canAlerts && alerts.data === null && alerts.status !== 'error') || (canReceptions && receptions.data === null && receptions.status !== 'error');
  if (waiting) return <LoadingIndicator />;
  const failed = (canAlerts && alerts.status === 'error' && alerts.data === null) || (canReceptions && receptions.status === 'error' && receptions.data === null);
  if (failed && entries.length === 0) {
    const failure = alerts.status === 'error' ? alerts : receptions;
    return <ErrorBlock error={failure.status === 'error' ? failure.error : null} onRetry={failure.reload} />;
  }
  if (entries.length === 0) {
    return (
      <EmptyState icon={ScrollText} title={t('eventLog.emptyTitle')}>
        {filter === 'all' ? t('eventLog.emptyText') : t('eventLog.emptyFiltered')}
      </EmptyState>
    );
  }
  return (
    <ol className="event-log" aria-label={t('eventLog.label')}>
      {entries.map((entry) => (
        <li key={entry.id} className="event-log-item" data-level={entry.level}>
          <Badge tone={TONES[entry.level]}>{t(`eventLog.level.${entry.level}`)}</Badge>
          <span className="event-log-text">{entry.text}</span>
          <time className="event-log-time" dateTime={entry.time}>
            {formatDateTime(new Date(entry.time), 'utc')}
          </time>
        </li>
      ))}
    </ol>
  );
}
