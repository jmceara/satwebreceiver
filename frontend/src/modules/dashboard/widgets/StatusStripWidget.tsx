// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleCheck, LockKeyhole, LockKeyholeOpen, RadioTower, Server, TriangleAlert, type LucideIcon } from 'lucide-react';
import { useCallback, useEffect } from 'react';
import { Link } from 'react-router';

import { ALERTS_CHANGED_EVENT, ALERTS_CHANNEL, isAlertNotice } from '../../../api/alerts';
import { useRequest } from '../../../api/useRequest';
import { useCan } from '../../../app/permissions';
import { Icon } from '../../../components/Icon';
import { SatelliteIcon } from '../../../components/stationIcons';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit } from '../../../shared/charts/historyModel';
import { usePipelines } from '../../pipeline-manager/usePipelines';
import { usePageData } from '../data/PageData';
import { useSystemOverview } from '../useSystemOverview';
import { clockOf, sameDay, satelliteName, useDayText, useNow } from './imageText';
import { liveValueOf } from './liveValue';
import { useNewestImages } from './newestImages';
import { useWidgetServices } from './services';
import { receptionOf } from './receptionState';
import { useUptimeText } from './uptimeText';
import { useReceiver } from './useReceiver';

type Tone = 'good' | 'info' | 'bad' | 'none';

function Content({ icon, name, title, note }: { readonly icon: LucideIcon; readonly name: string; readonly title: string; readonly note: string }) {
  return (
    <>
      <span className="status-icon">
        <Icon icon={icon} />
      </span>
      <span className="status-text">
        <b>
          <span className="visually-hidden">{name}: </span>
          {title}
        </b>
        <small title={note}>{note === '' ? '\u00a0' : note}</small>
      </span>
    </>
  );
}

/** The alerts that are active and that nobody acknowledged: how many, and the last one raised. */
function useActiveAlerts(enabled: boolean) {
  const { content } = useWidgetServices();
  const { api, socket } = content;
  const load = useCallback((signal: AbortSignal) => (enabled ? api.getAlerts({ state: 'active', acknowledged: false, limit: 1 }, { signal }) : Promise.resolve(null)), [api, enabled]);
  const request = useRequest(load);
  const { reload } = request;
  useEffect(() => {
    if (!enabled) return undefined;
    window.addEventListener(ALERTS_CHANGED_EVENT, reload);
    const unsubscribe = socket.subscribe(ALERTS_CHANNEL, isAlertNotice, { onEvent: reload });
    return () => {
      window.removeEventListener(ALERTS_CHANGED_EVENT, reload);
      unsubscribe();
    };
  }, [socket, enabled, reload]);
  return request;
}

/**
 * The status strip of style A (task 412, look of the approved mockup): the station, the satellite, the carrier, the reception and the
 * alerts, each with one line about it. What the station does not answer is a dash, never a good state.
 */
export default function StatusStripWidget() {
  const { t, has, formatNumber } = useI18n();
  const { overview, processing } = useWidgetServices();
  const canAlerts = useCan('alerts.view');
  const canImages = useCan('images.view');
  const system = useSystemOverview(overview);
  const pipelines = usePipelines(processing.pipelines);
  const receiver = useReceiver().data;
  const newest = useNewestImages(1, canImages);
  const alerts = useActiveAlerts(canAlerts);
  const { monitor } = usePageData();
  const uptimeText = useUptimeText();
  const dayText = useDayText();
  const now = useNow();

  const live = (name: string) => (monitor.status === 'ready' && !monitor.stale ? liveValueOf(monitor.measurement(name)) : null);
  const instances = pipelines.status === 'ready' ? pipelines.list.instances : [];
  const main = instances.find((entry) => entry.state.name !== 'Stopped' && entry.state.name !== 'Available') ?? instances[0];
  const locked = live('pipeline.locked');
  const reception = receptionOf(main, locked);
  const stateKey = system.status === 'ready' ? `states.${system.state.state.toLowerCase()}` : '';
  const frequency = receiver?.status?.settings?.frequencyHz ?? null;
  const mer = live('pipeline.mer_db');
  const last = newest.status === 'ready' ? newest.items[0]?.indexedAt : undefined;
  const alert = alerts.data?.items[0];
  const total = alerts.data?.total ?? null;
  const sourceKey = alert === undefined ? '' : `alerts.source.${alert.source.replaceAll('.', '_')}`;
  const running = system.status === 'ready' && system.state.state === 'Running' && !system.stale;

  const cells: readonly { readonly key: string; readonly tone: Tone; readonly icon: LucideIcon; readonly title: string; readonly note: string }[] = [
    {
      key: 'station', icon: Server, tone: running ? 'good' : system.status === 'loading' ? 'none' : 'bad',
      title: system.status !== 'ready' ? '—' : system.stale ? t('mission.strip.noAnswer') : has(stateKey) ? t(stateKey as TranslationKey) : system.state.state,
      note: system.status === 'ready' ? t('mission.strip.up', { time: uptimeText(system.uptimeSeconds) }) : '',
    },
    {
      key: 'satellite', icon: SatelliteIcon, tone: main === undefined ? 'none' : 'info',
      title: main === undefined ? t('mission.strip.noPipeline') : main.satellite === null ? main.name : satelliteName(main.satellite),
      note: [frequency === null ? null : t('mission.strip.mhz', { value: formatNumber(frequency / 1e6, { minimumFractionDigits: 1, maximumFractionDigits: 4 }) }), main?.pipeline ?? null].filter((part) => part !== null).join(', '),
    },
    {
      key: 'carrier', icon: locked === 1 ? LockKeyhole : LockKeyholeOpen, tone: locked === 1 ? 'good' : locked === null ? 'none' : 'bad',
      title: locked === null ? '—' : t(locked === 1 ? 'mission.strip.locked' : 'mission.strip.notLocked'),
      note: mer === null ? '' : `MER ${formatWithUnit(mer, 'dB', formatNumber)}`,
    },
    {
      key: 'reception', icon: RadioTower, tone: reception === 'locked' ? 'good' : reception === 'none' || reception === 'stopped' ? 'none' : 'bad',
      title: t(`mission.strip.reception.${reception}`),
      note: last === undefined ? (canImages && newest.status === 'ready' ? t('mission.strip.noImage') : '') : t('mission.strip.lastImage', { time: sameDay(last, now) ? new Date(last).toISOString().slice(11, 19) : `${dayText(last)}, ${clockOf(last)}` }),
    },
  ];
  return (
    <div className="status-strip" data-cells={canAlerts ? 5 : 4}>
      {cells.map((cell) => (
        <div key={cell.key} className="status-cell" data-tone={cell.tone}>
          <Content icon={cell.icon} name={t(`mission.strip.name.${cell.key}` as TranslationKey)} title={cell.title} note={cell.note} />
        </div>
      ))}
      {canAlerts && (
        <Link className="status-cell" data-tone={total === null ? 'none' : total > 0 ? 'bad' : 'good'} to="/alerts">
          <Content
            icon={total === 0 ? CircleCheck : TriangleAlert}
            name={t('mission.strip.name.alerts')}
            title={total === null ? '—' : total === 0 ? t('mission.strip.noAlerts') : total === 1 ? t('mission.strip.oneAlert') : t('mission.strip.alerts', { count: formatNumber(total) })}
            note={total === 0 ? t('mission.strip.nothing') : alert === undefined ? '' : has(sourceKey) ? t(sourceKey as TranslationKey) : alert.source}
          />
        </Link>
      )}
    </div>
  );
}
