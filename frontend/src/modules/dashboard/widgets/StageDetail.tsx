// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import { RANGE_SECONDS } from '../../../api/metricsHistory';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit } from '../../../shared/charts/historyModel';
import { PanelChart } from '../../../shared/charts/PanelChart';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import { NOT_STORED, type DrawnStage, type StageId } from '../data/chain';
import { lossShare, PACKET_LOSS } from '../data/packetLoss';
import { useHistory, usePageData } from '../data/PageData';
import { panelSeries } from '../data/panelSeries';
import type { ChainView } from '../data/useChain';
import { satelliteName } from './imageText';
import { useReceiver } from './useReceiver';

interface StageChart {
  readonly series: string;
  readonly label: TranslationKey;
  readonly unit: string;
  /** A counter is drawn as how much it grew in this many seconds. */
  readonly per?: number;
  readonly factor?: number;
}

/** The two charts of each stage (approved mockup). */
const CHARTS: Readonly<Record<StageId, readonly StageChart[]>> = {
  receiver: [
    { series: 'pipeline.input_samples_per_second', label: 'chain.chart.rate', unit: 'MS/s', factor: 1e-6 },
    { series: 'pipeline.signal_level_dbfs', label: 'chain.chart.level', unit: 'dBFS' },
  ],
  demodulator: [
    { series: 'pipeline.mer_db', label: 'chain.chart.mer', unit: 'dB' },
    { series: 'pipeline.carrier_offset_hz', label: 'chain.chart.carrier', unit: 'Hz' },
  ],
  'frame-sync': [
    { series: 'pipeline.frames_synchronized', label: 'chain.chart.frames', unit: 'frames/s', per: 1 },
    { series: 'pipeline.markers_with_errors', label: 'chain.chart.markers', unit: '/s', per: 1 },
  ],
  'error-correction': [
    { series: 'pipeline.channel_error_rate_percent', label: 'chain.chart.channelErrors', unit: '%' },
    { series: 'pipeline.rs_octets_corrected', label: 'chain.chart.octets', unit: '/s', per: 1 },
  ],
  packets: [
    { series: PACKET_LOSS, label: 'chain.chart.loss', unit: '%' },
    { series: 'pipeline.packets_received', label: 'chain.chart.packets', unit: 'packets/s', per: 1 },
  ],
  images: [
    { series: 'pipeline.images_received', label: 'chain.chart.images', unit: 'images/h', per: 3_600 },
    { series: 'pipeline.images_discarded_incomplete', label: 'chain.chart.incomplete', unit: 'images/h', per: 3_600 },
  ],
  storage: [
    { series: 'pipeline.products_stored', label: 'chain.chart.stored', unit: 'images/h', per: 3_600 },
    { series: 'storage.volume0_used_percent', label: 'chain.chart.disk', unit: '%' },
  ],
};
/** Units of a rate are words, so they are translated. */
const RATE_UNITS: Readonly<Record<string, TranslationKey>> = { 'frames/s': 'chain.unit.frames', '/s': 'chain.unit.perSecond', 'packets/s': 'chain.unit.packets', 'images/h': 'chain.unit.imagesHour' };
const COLORS = ['var(--chain-line-1)', 'var(--chain-line-2)'] as const;

export function stageNameKey(id: StageId): TranslationKey {
  return `chain.stage.${id}` as TranslationKey;
}

/** The figures of the chosen stage, each only when the station gives it. */
function useFacts(view: ChainView, stage: DrawnStage): readonly (readonly [string, string])[] {
  const { t, formatNumber } = useI18n();
  const { monitor } = usePageData();
  const receiver = useReceiver().data;
  const { live, raw } = view;
  const count = (value: number | null | undefined) => (value === null || value === undefined ? null : formatNumber(value));
  const withUnit = (value: number | null, unit: string) => (value === null ? null : formatWithUnit(value, unit, formatNumber));
  const of = (name: string) => count(live(name));
  const event = (id: string, name: string) => count(raw(id)?.events.find((entry) => entry.reason === name)?.count);
  const sum = (names: readonly string[]) => {
    const present = names.map(live).filter((value): value is number => value !== null);
    return present.length === 0 ? null : present.reduce((total, value) => total + value, 0);
  };
  const facts: [TranslationKey, string | null][] = [];
  switch (stage.id) {
    case 'receiver': {
      const status = receiver?.status ?? null;
      const settings = status?.settings ?? null;
      const gain = settings?.gain;
      const agc = settings?.agc;
      const bias = status?.biasTee;
      facts.push(
        ['chain.fact.device', receiver === null ? null : (receiver.device.model ?? receiver.device.id)],
        ['chain.fact.frequency', settings === null ? null : `${formatNumber(settings.frequencyHz)} Hz`],
        ['chain.fact.sampleRate', settings === null ? null : `${formatNumber(settings.sampleRateSps)} S/s`],
        ['chain.fact.gain', gain === undefined ? null : 'preset' in gain ? `${gain.preset} ${String(gain.index)}` : 'overallDb' in gain ? `${formatNumber(gain.overallDb)} dB` : null],
        ['chain.fact.agc', agc === undefined ? null : (agc.mode ?? t('chain.off'))],
        ['chain.fact.biasTee', bias?.enabled === true ? t('chain.on') : bias?.enabled === false ? t('chain.off') : null],
        ['chain.fact.sampleLoss', monitor.status === 'ready' ? of('reception.sample_loss') : null],
        ['chain.fact.queueGaps', event('receiver', 'queue_gaps')],
      );
      break;
    }
    case 'demodulator': {
      const locked = live('pipeline.locked');
      facts.push(
        ['chain.fact.locked', locked === null ? null : t(locked === 1 ? 'chain.yes' : 'chain.no')],
        ['chain.fact.mer', withUnit(live('pipeline.mer_db'), 'dB')],
        ['chain.fact.snr', withUnit(live('pipeline.snr_db'), 'dB')],
        ['chain.fact.carrier', withUnit(live('pipeline.carrier_offset_hz'), 'Hz')],
        ['chain.fact.level', withUnit(live('pipeline.signal_level_dbfs'), 'dBFS')],
      );
      break;
    }
    case 'frame-sync':
      facts.push(
        ['chain.fact.synchronized', count(stage.out)],
        ['chain.fact.syncLosses', event('frame-sync', 'sync_losses')],
        ['chain.fact.syncSlips', event('frame-sync', 'sync_slips')],
        ['chain.fact.markers', event('frame-sync', 'markers_with_errors')],
      );
      break;
    case 'error-correction':
      facts.push(
        ['chain.fact.decoded', count(stage.out)],
        ['chain.fact.uncorrectable', count(stage.leaks.find((leak) => leak.id === 'uncorrectable')?.count)],
        ['chain.fact.channelErrors', withUnit(live('pipeline.channel_error_rate_percent'), 'percent')],
        ['chain.fact.octets', of('pipeline.rs_octets_corrected')],
        ['chain.fact.dataErrors', of('pipeline.data_errors')],
      );
      break;
    case 'packets': {
      const lost = stage.leaks.find((leak) => leak.id === 'sequence_gap')?.count ?? null;
      facts.push(
        ['chain.fact.packets', count(stage.out)],
        ['chain.fact.packetsLost', count(lost)],
        ['chain.fact.loss', withUnit(lossShare(stage.out, lost), 'percent')],
        ['chain.fact.skipped', count(stage.leaks.find((leak) => leak.id === 'skipped')?.count)],
        ['chain.fact.files', count(raw('files')?.out)],
      );
      break;
    }
    case 'images': {
      const newest = monitor.status === 'ready' ? monitor.measurement('pipeline.last_reception')?.value : null;
      facts.push(
        ['chain.fact.images', count(stage.out)],
        ['chain.fact.incomplete', count(stage.leaks.find((leak) => leak.id === 'incomplete')?.count)],
        ['chain.fact.unhandled', of('pipeline.files_unhandled')],
        ['chain.fact.lastReception', typeof newest === 'string' && newest.length >= 19 ? `${newest.slice(11, 19)} UTC` : null],
      );
      break;
    }
    case 'storage':
      facts.push(
        ['chain.fact.stored', of('pipeline.products_stored')],
        ['chain.fact.notStored', count(sum(NOT_STORED))],
        ['chain.fact.failures', of('pipeline.storage_failures')],
        ['chain.fact.productsLost', of('pipeline.products_lost')],
        ['chain.fact.emwin', of('pipeline.emwin_products')],
      );
      break;
  }
  return facts.flatMap(([key, value]) => (value === null ? [] : [[t(key), value] as const]));
}

/** What the chosen stage does, its figures and its two charts over the range of the page. */
export function StageDetail({ view, stage, height = 225 }: { readonly view: ChainView; readonly stage: DrawnStage; readonly height?: number }) {
  const { t } = useI18n();
  const { monitor, catalogue, zoom } = usePageData();
  const range = usePageSettings().range ?? DEFAULT_PAGE_RANGE;
  const charts = CHARTS[stage.id];
  const kept = useMemo(() => (catalogue.status === 'ready' ? charts.map((chart) => chart.series).filter((name) => catalogue.byName.has(name)) : []), [catalogue, charts]);
  const history = useHistory(kept, range);
  const facts = useFacts(view, stage);
  const satellite = view.chain === null ? '' : satelliteName(view.chain.instance);
  const now = monitor.status === 'ready' ? Math.floor(Date.parse(monitor.snapshot.time) / 1000) : (history.to ?? 0);
  const [from, to] = zoom ?? [now - RANGE_SECONDS[range], now];
  return (
    <div className="stage-detail" data-stage={stage.id}>
      <div>
        <h3>{t(stageNameKey(stage.id))}</h3>
        <p>{t(`chain.about.${stage.id}` as TranslationKey, { instance: satellite })}</p>
        {stage.counted ? null : <p className="stage-missing">{t('chain.noCounter')}</p>}
        <dl>
          {facts.map(([name, value]) => (
            <div key={name}>
              <dt>{name}</dt>
              <dd>{value}</dd>
            </div>
          ))}
        </dl>
      </div>
      {charts.map((chart, index) => {
        const unitKey = RATE_UNITS[chart.unit];
        const unit = unitKey === undefined ? chart.unit : t(unitKey);
        const { times, values } = panelSeries(history.series.get(chart.series), chart.per, chart.factor);
        return (
          <div key={chart.series} className="stage-chart">
            <p className="stage-chart-title">
              <span>{t(chart.label)}</span>
              <span>{unit}</span>
            </p>
            {catalogue.status === 'ready' && !kept.includes(chart.series) ? (
              <p className="hchart-empty">{t('cards.notKept')}</p>
            ) : (
              <PanelChart label={t(chart.label)} unit={unit} times={times} values={values} from={from} to={to} height={height} color={COLORS[index] ?? COLORS[0]} />
            )}
          </div>
        );
      })}
    </div>
  );
}
