// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useMemo, useState } from 'react';

import { canCompare, RANGE_SECONDS, type HistoryRange } from '../../../api/metricsHistory';
import { EmptyState } from '../../../components/EmptyState';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { ChartLine } from 'lucide-react';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { ANALYTICS_COLORS, buildChartModel, widerSteps, type ChartSource, type LivePoint } from '../../../shared/charts/chartModel';
import { HistoryChart, CHART_VIEWS, type ChartView, type ZoomWindow } from '../../../shared/charts/HistoryChart';
import { formatWithUnit, unitSymbol } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { useDashboardLook, type DashboardLook } from '../../../shared/widgets/look';
import { usePageActions } from '../../../shared/widgets/pageActions';
import { usePageSettings } from '../../../shared/widgets/pageSettings';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate, type ReadyCatalogue } from './HistoryGate';
import { DEFAULT_RANGE, liveValueOf } from './NumberCardWidget';

/** The series of each chart choice (the names of the monitor; a name the station does not keep is said so on the chart). */
export const CHART_PRESETS: Readonly<Record<string, readonly string[]>> = {
  signal: ['pipeline.snr_db', 'pipeline.mer_db'],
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
  reassembly: ['pipeline.vcdus_skipped'],
};

/** What style B draws in a preset instead (approved mockup): the load of the program beside the computer's, and the images alone. */
const ANALYTICS_PRESETS: Readonly<Record<string, readonly string[]>> = {
  images: ['pipeline.images_received'],
  host: ['cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent'],
};

/** What the figures of each chart are, under its title in style B. */
const SUBTITLES: Readonly<Record<string, TranslationKey>> = {
  signal: 'analytics.about.signal',
  packets: 'analytics.about.perMinute',
  images: 'analytics.about.images',
  host: 'analytics.about.host',
  temperature: 'analytics.about.temperature',
  storage: 'analytics.about.storage',
  level: 'analytics.about.level',
  carrier: 'analytics.about.carrier',
  'channel-errors': 'analytics.about.channelErrors',
  corrections: 'analytics.about.corrections',
  frames: 'analytics.about.perMinute',
  ratio: 'analytics.about.ratio',
  reassembly: 'analytics.about.perMinute',
};
/** The names of the legend of style B, where the title says the rest. */
const SHORT_LABELS: Readonly<Record<string, TranslationKey>> = {
  'pipeline.packets_received': 'analytics.received',
  'pipeline.packets_lost': 'analytics.lostPackets',
  'pipeline.snr_db': 'analytics.title.snr',
};
/** Charts whose zero says nothing: a surface or a bar from zero would hide what they show. */
const LINE_ONLY: ReadonlySet<string> = new Set(['level', 'ratio', 'storage']);
const LINE_VIEWS: readonly ChartView[] = ['line', 'table'];
/** Most steps style B draws, in bars and in lines. */
const WIDE_BARS = 36;
const WIDE_LINES = 150;

export function seriesOf(options: WidgetProps['options'], look: DashboardLook = 'story'): readonly string[] {
  const chart = String(options['chart'] ?? 'signal');
  if (chart === 'custom') {
    const own = options['series'];
    return Array.isArray(own) ? (own as readonly string[]) : [];
  }
  return (look === 'analytics' ? ANALYTICS_PRESETS[chart] : undefined) ?? CHART_PRESETS[chart] ?? [];
}

function viewOf(value: unknown): ChartView {
  return CHART_VIEWS.find((view) => view === value) ?? 'line';
}

function Chart({ id, names, options, catalogue }: { readonly id: string; readonly names: readonly string[]; readonly options: WidgetProps['options']; readonly catalogue: ReadyCatalogue }) {
  const { t, formatNumber } = useI18n();
  const analytics = useDashboardLook() === 'analytics';
  const preset = String(options['chart'] ?? 'signal');
  const labelOf = useSeriesLabel();
  const settings = usePageSettings();
  const { monitor, zoom: sharedZoom, zoomRange, setZoom: setSharedZoom } = usePageData();
  const actions = usePageActions();
  // The range of the page is the one the chart follows; a choice made on the chart itself holds until the page range changes.
  const pageRange = settings.range ?? DEFAULT_RANGE;
  const [own, setOwn] = useState<{ readonly value: HistoryRange; readonly base: HistoryRange } | null>(null);
  const synced = settings.syncZoom !== false;
  const range = (synced ? zoomRange : null) ?? (own !== null && own.base === pageRange ? own.value : pageRange);
  const pageCompare = settings.compare ?? false;
  // As the range: a choice made on the chart holds until the page changes its own.
  const [ownCompare, setOwnCompare] = useState<{ readonly value: boolean; readonly base: boolean } | null>(null);
  const compare = ownCompare !== null && ownCompare.base === pageCompare ? ownCompare.value : pageCompare;
  const views = analytics && LINE_ONLY.has(preset) ? LINE_VIEWS : CHART_VIEWS;
  const [chosen, setView] = useState<ChartView>(viewOf(options['kind']));
  const view = views.includes(chosen) ? chosen : 'line';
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
        const short = analytics ? SHORT_LABELS[name] : undefined;
        return { name, label: short === undefined ? labelOf(name) : t(short), unit: info?.unit ?? answer?.unit ?? '', kind: info?.kind ?? null, history: answer };
      }),
    [names, catalogue, shown.series, labelOf, analytics, t],
  );

  const stepSeconds = shown.stepSeconds ?? 60;
  // A chart of counters only is drawn per minute, whatever the step, and says so beside its title; a mixed one names the increase on each series.
  // The images of style B are counted in each step instead.
  const counted = analytics && preset === 'images';
  const counters = !counted && kept.length > 0 && kept.every((name) => catalogue.byName.get(name)?.kind === 'counter');
  const units = [...new Set(sources.filter((source) => source.kind !== null).map((source) => unitSymbol(source.unit)))];
  const unitText = counters ? t('charts.perMinute') : units.length === 1 ? (units[0] ?? '') : '';
  const model = useMemo(
    () => {
      const full = buildChartModel({
        sources,
        kind: view === 'area' || view === 'bars' ? view : 'line',
        compare: compare && canCompare(range),
        rangeSeconds: RANGE_SECONDS[range],
        stepSeconds,
        live,
        hidden,
        previousLabel: t('charts.previous'),
        increaseLabel: counters || counted ? '' : t('charts.increase'),
        perMinute: counters,
        ...(analytics ? { colors: ANALYTICS_COLORS, patterns: true } : {}),
      });
      return analytics && view !== 'table' ? widerSteps(full, view === 'bars' || counted ? WIDE_BARS : WIDE_LINES, counted) : full;
    },
    [sources, view, compare, range, stepSeconds, live, hidden, t, counters, counted, analytics],
  );
  const subtitle = SUBTITLES[preset];
  const total = counted ? (shown.series.get(names[0] ?? '')?.summary.change ?? null) : null;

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
      onCompare={(value) => {
        setOwnCompare({ value, base: pageCompare });
      }}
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
      {...(analytics
        ? {
            analytics: {
              subtitle: subtitle === undefined ? unitText : t(subtitle),
              views,
              stacked: preset === 'packets',
              single: t(counted ? 'analytics.total' : 'analytics.now'),
              ...(counted ? { figure: t('analytics.images', { count: formatWithUnit(total, 'count', formatNumber) }) } : counters ? { after: ` ${t('analytics.eachMinute')}` } : {}),
            },
          }
        : {})}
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
  const look = useDashboardLook();
  const names = useMemo(() => seriesOf(options, look), [options, look]);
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
