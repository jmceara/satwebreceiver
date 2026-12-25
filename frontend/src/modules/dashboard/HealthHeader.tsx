// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronRight, CircleCheck, OctagonAlert, TriangleAlert } from 'lucide-react';

import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { formatWithUnit } from '../../shared/charts/historyModel';
import { useSeriesLabel } from '../../shared/charts/seriesLabel';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { REFERENCE_MER_DB, type HealthPartId } from './data/healthScore';
import { usePageData } from './data/PageData';
import { satelliteName } from './widgets/imageText';
import { HistoryGate } from './widgets/HistoryGate';
import { liveValueOf } from './widgets/liveValue';
import { useWidgetServices } from './widgets/services';
import { useUptimeText } from './widgets/uptimeText';
import { useHealth } from './widgets/useHealth';

/** Where each reason is explained: a page of the style and a widget of its shipped layout. */
const WHERE: Readonly<Record<HealthPartId, readonly [page: string, widget: string]>> = {
  loss: ['processing', 'chart-packets'],
  lock: ['processing', 'pipeline'],
  margin: ['processing', 'chart-signal'],
  sync: ['processing', 'losses'],
  computer: ['system', 'chart-host'],
};

const BANDS = { good: CircleCheck, fair: TriangleAlert, poor: OctagonAlert } as const;
const COUNTS = { 1: 'healthHeader.one', 2: 'healthHeader.two', 3: 'healthHeader.three', 4: 'healthHeader.four', 5: 'healthHeader.five' } as const;
/** From this many points a reason is drawn as serious. */
const SERIOUS_POINTS = 15;

function Body({ available, open }: { readonly available: ReadonlySet<string>; readonly open: (page: string, widget: string) => void }) {
  const { t, formatNumber } = useI18n();
  const labelOf = useSeriesLabel();
  const uptimeText = useUptimeText();
  const { monitor } = usePageData();
  const { processing } = useWidgetServices();
  const pipelines = usePipelines(processing.pipelines);
  const health = useHealth(available);
  const { result, waiting } = health;
  const instance = pipelines.status === 'ready' ? pipelines.list.instances.find((entry) => entry.state.name === 'Running') : undefined;
  const satellite = instance?.satellite ?? null;
  const uptime = monitor.status === 'ready' ? liveValueOf(monitor.measurement('general.uptime')) : null;

  const reasons = result.parts
    .flatMap((part) => (part.points === null || part.points === 0 ? [] : [{ id: part.id, points: part.points }]))
    .sort((a, b) => b.points - a.points);
  const loss = result.lossPercent;
  const lossText = loss === null ? '—' : formatWithUnit(loss, 'percent', formatNumber);

  function detail(id: HealthPartId): string {
    switch (id) {
      case 'loss':
        return t('healthHeader.detail.loss', { count: formatNumber(health.packetsLost ?? 0), share: lossText });
      case 'lock':
        return t('healthHeader.detail.lock', { share: formatWithUnit(100 * (health.lockedShare ?? 0), 'percent', formatNumber) });
      case 'margin':
        return t('healthHeader.detail.margin', { mer: formatWithUnit(health.merDb, 'dB', formatNumber), reference: REFERENCE_MER_DB });
      case 'sync':
        return t('healthHeader.detail.sync', { count: formatNumber(health.syncLosses ?? 0) });
      case 'computer':
        return health.computer
          .filter((entry) => entry.state === 'warning' || entry.state === 'error')
          .map((entry) => `${labelOf(entry.name)}: ${t(entry.state === 'error' ? 'health.state.error' : 'health.state.warning')}`)
          .join(' · ');
    }
  }

  const first = reasons[0]?.id;
  // One packet in N, while N is a number people read at a glance.
  const oneIn = loss === null || loss <= 0 ? null : Math.round(100 / loss);
  const headline =
    result.score === null
      ? t(waiting ? 'healthHeader.reading' : 'healthHeader.noScore')
      : first === undefined
        ? t('healthHeader.well')
        : first === 'loss' && oneIn !== null
          ? oneIn >= 2 && oneIn <= 50
            ? t('healthHeader.lossOneIn', { count: oneIn })
            : t('healthHeader.lossShare', { share: lossText })
          : t(`healthHeader.first.${first}`);
  const summary =
    result.score === null
      ? waiting
        ? t('health.loading')
        : result.reason === null
          ? ''
          : t(`health.reason.${result.reason}`)
      : reasons.length === 0
        ? t('healthHeader.none')
        : t(COUNTS[Math.min(5, reasons.length) as keyof typeof COUNTS]);

  return (
    <section className="health-header" aria-labelledby="health-header-title">
      <div className="health-score-side">
        <h2 id="health-header-title">{t('healthHeader.title')}</h2>
        <p className="health-big">
          {result.score === null ? '—' : formatNumber(result.score)}
          <small>{t('healthHeader.of')}</small>
        </p>
        {result.band !== null && (
          <p className="health-verdict" data-band={result.band}>
            <Icon icon={BANDS[result.band]} />
            {t(`health.band.${result.band}`)}
          </p>
        )}
        <div className="health-line" aria-hidden="true">
          {result.score !== null && result.score > 0 && <i style={{ flexGrow: result.score }} />}
          {result.score === null
            ? null
            : reasons.map((reason) => <i key={reason.id} data-lost={reason.points >= SERIOUS_POINTS ? 'much' : 'some'} style={{ flexGrow: reason.points }} />)}
        </div>
        <p className="health-station">
          {satellite !== null && `${satelliteName(satellite)} · `}
          {uptime !== null && t('healthHeader.up', { time: uptimeText(Math.floor(uptime)) })}
        </p>
        <p className="health-basis">{t('healthHeader.basis')}</p>
      </div>
      <div className="health-why">
        <p className="health-headline">{headline}</p>
        <p className="health-summary-line">{summary}</p>
        {result.score !== null && reasons.length > 0 && (
          <ul>
            {reasons.map((reason) => (
              <li key={reason.id}>
                <button
                  type="button"
                  onClick={() => {
                    open(...WHERE[reason.id]);
                  }}
                >
                  <span className="health-points" data-lost={reason.points >= SERIOUS_POINTS ? 'much' : 'some'}>
                    <span className="visually-hidden">{t('health.takes', { points: reason.points })}</span>
                    <span aria-hidden="true">−{reason.points}</span>
                  </span>
                  <span>
                    <b>{t(`healthHeader.reason.${reason.id}`)}</b>
                    <small>{detail(reason.id)}</small>
                  </span>
                  <Icon icon={ChevronRight} />
                </button>
              </li>
            ))}
          </ul>
        )}
      </div>
    </section>
  );
}

/**
 * The health of the station above every page of style B (task 411, look of the approved mockup): the proposed score of the last hour,
 * always called proposed, and each reason that took points, which opens the widget that explains it.
 */
export function HealthHeader({ open }: { readonly open: (page: string, widget: string) => void }) {
  return <HistoryGate>{(catalogue) => <Body available={new Set(catalogue.list.series.map((entry) => entry.name))} open={open} />}</HistoryGate>;
}
