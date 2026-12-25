// SPDX-License-Identifier: GPL-3.0-or-later

import { Bell, CircleAlert, ScrollText, TriangleAlert, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';

import { ALERTS_CHANNEL, isAlertNotice, type AlertRecord } from '../../../api/alerts';
import { RANGE_SECONDS } from '../../../api/metricsHistory';
import type { Reception } from '../../../api/types';
import { useRequest } from '../../../api/useRequest';
import { useCan } from '../../../app/permissions';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { Icon } from '../../../components/Icon';
import { PictureIcon, SignalIcon } from '../../../components/stationIcons';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { useDashboardLook } from '../../../shared/widgets/look';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import type { WidgetProps } from '../../../shared/widgets/types';
import { risesOf } from '../data/keyFigures';
import { useHistory, usePageData } from '../data/PageData';
import { clampWindow } from '../data/zoomWindow';
import { clockOf, sameDay, useDayText, useImageName, useNow } from './imageText';
import { useNewestImages } from './newestImages';
import { useWidgetServices } from './services';

export type EventLevel = 'information' | 'warning' | 'error';

export const EVENT_TOPICS = ['images', 'signal', 'system'] as const;
export type EventTopic = (typeof EVENT_TOPICS)[number];

/** One line of the log: an alert, a reception, an image or a lost lock, from the station's own records. */
export interface LogEntry {
  readonly id: string;
  readonly time: string;
  readonly level: EventLevel;
  readonly kind: 'alert' | 'reception' | 'image' | 'lock';
  /** The filter that shows it. */
  readonly topic: EventTopic;
  readonly text: string;
}

/** Lines of each source, and in all. */
export const SOURCE_LIMIT = 30;
export const SHOWN_LIMIT = 40;
const MISSION_LIMIT = 80;

const LEVEL_RANK: Readonly<Record<EventLevel, number>> = { information: 0, warning: 1, error: 2 };

/** What an alert is about, from the first part of its source. */
export function topicOfAlert(source: string): EventTopic {
  if (source.startsWith('products')) return 'images';
  return /^(signal|pipeline|reception|device)/.test(source) ? 'signal' : 'system';
}

function iconOf(entry: LogEntry): LucideIcon {
  if (entry.level !== 'information') return entry.level === 'error' ? CircleAlert : TriangleAlert;
  return entry.kind === 'image' ? PictureIcon : entry.kind === 'reception' ? SignalIcon : Bell;
}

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
 * The event log (task 409): the images, the alerts and the receptions the station recorded, newest first, by topic and by the level of its options. Each source is
 * read only when the person may see it; a log with nothing in it says so.
 */
export default function EventLogWidget({ options }: WidgetProps) {
  const { t, has, formatNumber, formatDateTime } = useI18n();
  const mission = useDashboardLook() === 'mission';
  const range = usePageSettings().range ?? DEFAULT_PAGE_RANGE;
  const { monitor, setZoom } = usePageData();
  // The lock lost is an event the station only counts: style A reads it from the history of the counter.
  const canMonitor = useCan('monitor.view');
  const measured = useHistory(mission && canMonitor ? ['pipeline.sync_losses'] : [], range);
  const losses = measured.series.get('pipeline.sync_losses');
  const canAlerts = useCan('alerts.view');
  const canReceptions = useCan('receptions.view');
  const alerts = useAlertEntries(canAlerts);
  const receptions = useReceptionEntries(canReceptions);
  const canImages = useCan('images.view');
  const images = useNewestImages(SOURCE_LIMIT, canImages);
  const imageItems = images.status === 'ready' ? images.items : null;
  const nameOf = useImageName();
  const dayText = useDayText();
  const now = useNow();
  const [topic, setTopic] = useState<EventTopic | 'all'>('all');
  const filter = String(options['level'] ?? 'all');

  const entries = useMemo<readonly LogEntry[]>(() => {
    const fromAlerts: LogEntry[] = (alerts.data?.items ?? []).map((alert) => ({
      id: `alert-${alert.id}`,
      time: alert.raised,
      level: levelOfAlert(alert),
      kind: 'alert',
      topic: topicOfAlert(alert.source),
      text: t('eventLog.alert', { source: has(`alerts.source.${alert.source.replaceAll('.', '_')}`) ? t(`alerts.source.${alert.source.replaceAll('.', '_')}` as TranslationKey) : alert.source, state: t(`eventLog.state.${alert.state}`) }),
    }));
    const fromReceptions: LogEntry[] = (receptions.data?.items ?? []).map((reception) => ({
      id: `reception-${reception.id}`,
      time: reception.startedAt,
      level: levelOfReception(reception),
      kind: 'reception',
      topic: 'signal',
      text: reception.inProgress
        ? t('eventLog.receptionOpen', { satellite: reception.satellite ?? reception.pipeline })
        : t(`eventLog.receptionEnd.${reception.endReason ?? 'stopped'}`, { satellite: reception.satellite ?? reception.pipeline }),
    }));
    const fromImages: LogEntry[] = (imageItems ?? []).map((product) => ({
      id: `image-${product.id}`,
      time: product.indexedAt,
      level: 'information',
      kind: 'image',
      topic: 'images',
      text: t('eventLog.image', { name: nameOf(product) }),
    }));
    const fromLosses: LogEntry[] = !mission
      ? []
      : risesOf(losses).map((rise) => ({
          id: `lock-${String(rise.time)}`,
          time: new Date(rise.time * 1000).toISOString(),
          level: 'warning',
          kind: 'lock',
          topic: 'signal',
          text: rise.count === 1 ? t('mission.events.lockLost') : t('mission.events.lockLostTimes', { count: formatNumber(rise.count) }),
        }));
    return mergeEntries([fromAlerts, fromReceptions, fromImages, fromLosses]).filter((entry) => passes(entry.level, filter));
  }, [alerts.data, receptions.data, imageItems, nameOf, filter, t, has, mission, losses, formatNumber]);

  if (!canAlerts && !canReceptions && !canImages) {
    return (
      <EmptyState icon={ScrollText} title={t('eventLog.noAccessTitle')}>
        {t('eventLog.noAccessText')}
      </EmptyState>
    );
  }
  const waiting = (canAlerts && alerts.data === null && alerts.status !== 'error') || (canReceptions && receptions.data === null && receptions.status !== 'error') || images.status === 'loading';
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
  const ofTopic = entries.filter((entry) => topic === 'all' || entry.topic === topic);
  const topics = (
    <div className="event-topics" role="group" aria-label={t('eventLog.topics')}>
      {(['all', ...EVENT_TOPICS] as const).map((value) => (
        <button
          key={value}
          type="button"
          aria-pressed={topic === value}
          onClick={() => {
            setTopic(value);
          }}
        >
          {t(`eventLog.topic.${value}`)}
        </button>
      ))}
    </div>
  );
  if (mission) {
    const end = monitor.status === 'ready' ? Date.parse(monitor.snapshot.time) / 1000 : now / 1000;
    const whole = [end - RANGE_SECONDS[range], end] as const;
    const inRange = ofTopic.filter((entry) => Date.parse(entry.time) / 1000 >= whole[0]).slice(0, MISSION_LIMIT);
    /** The charts show the event in the middle of an eighth of the range. */
    const half = Math.min(10_800, Math.max(300, RANGE_SECONDS[range] / 16));
    return (
      <>
        <WidgetHead place="suffix">{t('mission.events.about')}</WidgetHead>
        {topics}
        {inRange.length === 0 ? (
          <p className="event-none">{t('mission.events.none')}</p>
        ) : (
          <ol className="event-log" aria-label={t('eventLog.label')}>
            {inRange.map((entry) => (
              <li key={entry.id} data-level={entry.level}>
                <button
                  type="button"
                  onClick={() => {
                    const at = Date.parse(entry.time) / 1000;
                    setZoom(clampWindow(at - half, at + half, whole), range);
                  }}
                >
                  <Icon icon={iconOf(entry)} />
                  <time dateTime={entry.time} title={formatDateTime(new Date(entry.time), 'utc')}>
                    {sameDay(entry.time, now) ? new Date(entry.time).toISOString().slice(11, 19) : dayText(entry.time)}
                  </time>
                  <span>
                    {entry.level !== 'information' && <span className="visually-hidden">{t(`eventLog.level.${entry.level}`)}: </span>}
                    {entry.text}
                  </span>
                </button>
              </li>
            ))}
          </ol>
        )}
      </>
    );
  }
  const shown = ofTopic.slice(0, SHOWN_LIMIT);
  return (
    <>
      <WidgetHead place="extras">{topics}</WidgetHead>
      {shown.length === 0 ? (
        <p className="muted">{t('eventLog.emptyTopic')}</p>
      ) : (
        <ol className="event-log" aria-label={t('eventLog.label')} tabIndex={0}>
          {shown.map((entry) => (
            <li key={entry.id} data-level={entry.level}>
              <time dateTime={entry.time} title={formatDateTime(new Date(entry.time), 'utc')}>
                {sameDay(entry.time, now) ? clockOf(entry.time) : dayText(entry.time)}
              </time>
              <Icon icon={iconOf(entry)} />
              <span>
                {entry.level !== 'information' && <span className="visually-hidden">{t(`eventLog.level.${entry.level}`)}: </span>}
                {entry.text}
              </span>
            </li>
          ))}
        </ol>
      )}
    </>
  );
}
