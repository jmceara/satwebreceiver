// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useMemo, useState } from 'react';

import { canCompare, RANGE_SECONDS, type HistoryRange } from '../../../api/metricsHistory';
import { EmptyState } from '../../../components/EmptyState';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { ChartLine } from 'lucide-react';
import { useI18n } from '../../../i18n/useI18n';
import { buildChartModel, type ChartSource, type LivePoint } from '../../../shared/charts/chartModel';
import { HistoryChart, CHART_VIEWS, type ChartView, type ZoomWindow } from '../../../shared/charts/HistoryChart';
import { unitSymbol } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { usePageActions } from '../../../shared/widgets/pageActions';
import { usePageSettings } from '../../../shared/widgets/pageSettings';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate, type ReadyCatalogue } from './HistoryGate';
import { DEFAULT_RANGE, liveValueOf } from './NumberCardWidget';

/** The series of each chart choice (the names of the monitor; a name the station does not keep is said so on the chart). */
export const CHART_PRESETS: Readonly<Record<string, readonly string[]>> = {
  signal: ['pipeline.mer_db'],
  packets: ['pipeline.packets_received', 'pipeline.packets_lost'],
  images: ['pipeline.images_received', 'pipeline.files_reconstructed'],
  host: ['cpu.usage_percent', 'memory.used_percent'],
  temperature: ['temperature.cpu_celsius'],
  storage: ['storage.volume0_used_percent'],
  level: ['pipeline.signal_level_dbfs'],
  carrier: ['pipeline.carrier_offset_hz'],
  'channel-errors': ['pipeline.channel_error_rate_percent'],
  corrections: ['pipeline.rs_octets_corrected'],
  frames: ['pipeline.frames_synchronized', 'pipeline.frames_decoded'],
  ratio: ['pipeline.processing_ratio_percent'],
};

export function seriesOf(options: WidgetProps['options']): readonly string[] {
  const chart = String(options['chart'] ?? 'signal');
  if (chart === 'custom') {
    const own = options['series'];
    return Array.isArray(own) ? (own as readonly string[]) : [];
  }
  return CHART_PRESETS[chart] ?? [];
}

function viewOf(value: unknown): ChartView {
  return CHART_VIEWS.find((view) => view === value) ?? 'line';
}

function Chart({ id, names, options, catalogue }: { readonly id: string; readonly names: readonly string[]; readonly options: WidgetProps['options']; readonly catalogue: ReadyCatalogue }) {
  const { t } = useI18n();
  const labelOf = useSeriesLabel();
  const settings = usePageSettings();
  const { monitor, zoom: sharedZoom, zoomRange, setZoom: setSharedZoom } = usePageData();
  const actions = usePageActions();
  // The range of the page is the one the chart follows; a choice made on the chart itself holds until the page range changes.
  const pageRange = settings.range ?? DEFAULT_RANGE;
  const [own, setOwn] = useState<{ readonly value: HistoryRange; readonly base: HistoryRange } | null>(null);
  const synced = settings.syncZoom !== false;
  const range = (synced ? zoomRange : null) ?? (own !== null && own.base === pageRange ? own.value : pageRange);
  const [compare, setCompare] = useState(settings.compare ?? false);
  const [view, setView] = useState<ChartView>(viewOf(options['kind']));
  const [hidden, setHidden] = useState<ReadonlySet<string>>(() => new Set(Array.isArray(options['hiddenSeries']) ? options['hiddenSeries'] : []));
  const [moreOpen, setMoreOpen] = useState(false);
  const [ownZoom, setOwnZoom] = useState<ZoomWindow | null>(null);

  const kept = useMemo(() => names.filter((name) => catalogue.byName.has(name)), [names, catalogue]);
  const shown = useHistory(kept, range);

  const live = useMemo<LivePoint | null>(() => {
    if (monitor.status !== 'ready' || monitor.stale) return null;
    return {
      time: Math.floor(Date.parse(monitor.snapshot.time) / 1000),
      values: new Map(kept.map((name) => [name, liveValueOf(monitor.measurement(name))])),
    };
    // The snapshot changes with every sample; the measurement lookup is a function of it.
  }, [monitor, kept]);

  const zoom = synced ? sharedZoom : ownZoom;

  const sources = useMemo<readonly ChartSource[]>(
    () =>
      names.map((name) => {
        const info = catalogue.byName.get(name);
        const answer = shown.series.get(name);
        return { name, label: labelOf(name), unit: info?.unit ?? answer?.unit ?? '', kind: info?.kind ?? null, history: answer };
      }),
    [names, catalogue, shown.series, labelOf],
  );

  const stepSeconds = shown.stepSeconds ?? 60;
  // A chart of counters only says beside its title over how long each point counts; a mixed one says it on each series.
  const counters = kept.length > 0 && kept.every((name) => catalogue.byName.get(name)?.kind === 'counter');
  const perStep = !counters
    ? ''
    : stepSeconds === 60
      ? t('charts.perMinute')
      : stepSeconds % 60 !== 0
        ? t('charts.perSeconds', { step: stepSeconds })
        : t('charts.perMinutes', { step: Math.round(stepSeconds / 60) });
  const units = [...new Set(sources.filter((source) => source.kind !== null).map((source) => unitSymbol(source.unit)))];
  const unitText = counters ? perStep : units.length === 1 ? (units[0] ?? '') : '';
  const model = useMemo(
    () =>
      buildChartModel({
        sources,
        kind: view === 'area' || view === 'bars' ? view : 'line',
        compare: compare && canCompare(range),
        rangeSeconds: RANGE_SECONDS[range],
        stepSeconds,
        live,
        hidden,
        previousLabel: t('charts.previous'),
        increaseLabel: perStep === '' ? t('charts.increase') : '',
      }),
    [sources, view, compare, range, stepSeconds, live, hidden, t, perStep],
  );

  const setZoom = useCallback(
    (next: ZoomWindow | null) => {
      if (synced) setSharedZoom(next, range);
      else setOwnZoom(next);
    },
    [synced, setSharedZoom, range],
  );

  const title = names.length === 1 ? labelOf(names[0] ?? '') : t('charts.title');

  if (shown.status === 'error' && shown.series.size === 0) return <ErrorBlock error={shown.error} onRetry={shown.retry} />;
  if ((shown.status === 'loading' || shown.status === 'idle') && shown.series.size === 0 && kept.length > 0) return <LoadingIndicator />;

  return (
    <HistoryChart
      title={title}
      model={model}
      range={range}
      onRange={(next) => {
        setOwn({ value: next, base: pageRange });
        setOwnZoom(null);
        setSharedZoom(null);
      }}
      view={view}
      onView={(next) => {
        setView(next);
        actions?.saveOptions(id, { kind: next });
      }}
      compare={compare}
      canCompare={canCompare(range)}
      onCompare={setCompare}
      zoom={zoom}
      onZoom={setZoom}
      onToggleSeries={(name) => {
        const next = new Set(hidden);
        if (!next.delete(name)) next.add(name);
        setHidden(next);
        actions?.saveOptions(id, { hiddenSeries: [...next].slice(0, 8) });
      }}
      stepSeconds={stepSeconds}
      moreOpen={moreOpen}
      onMoreOpen={setMoreOpen}
      unitText={unitText}
      loading={shown.status === 'loading'}
    />
  );
}

/**
 * The large time-series chart of the dashboard (task 409): a preset of series or the ones chosen in the options, over a range,
 * with the controls of `HistoryChart`. The history comes from the page store; the live value of the monitor is appended to the
 * open step; *Pause* of the page freezes both.
 */
export default function TimeSeriesWidget({ id, options }: WidgetProps) {
  const { t } = useI18n();
  const names = useMemo(() => seriesOf(options), [options]);
  return (
    <HistoryGate>
      {(catalogue) =>
        names.length === 0 ? (
          <EmptyState icon={ChartLine} title={t('charts.chooseTitle')}>
            {t('charts.chooseText')}
          </EmptyState>
        ) : (
          <Chart id={id} names={names} options={options} catalogue={catalogue} />
        )
      }
    </HistoryGate>
  );
}
