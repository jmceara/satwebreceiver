// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useRef, useState, type ReactNode } from 'react';

import { canCompare, RANGE_SECONDS, type HistoryRange } from '../../../api/metricsHistory';
import { Button } from '../../../components/Button';
import { EmptyState } from '../../../components/EmptyState';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { Select } from '../../../components/Select';
import { ChartLine } from 'lucide-react';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { ANALYTICS_COLORS, buildChartModel, widerSteps, type ChartSource, type LivePoint } from '../../../shared/charts/chartModel';
import { HistoryChart, CHART_VIEWS, type ChartView, type ZoomWindow } from '../../../shared/charts/HistoryChart';
import { formatWithUnit, unitSymbol } from '../../../shared/charts/historyModel';
import { CHAIN_COLORS, IMAGE_STEPS, isLevel, MISSION_COLORS, panesOf } from '../../../shared/charts/missionPanes';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { useDashboardLook, type DashboardLook } from '../../../shared/widgets/look';
import { usePageActions } from '../../../shared/widgets/pageActions';
import { usePageSettings } from '../../../shared/widgets/pageSettings';
import type { WidgetProps } from '../../../shared/widgets/types';
import { PACKET_LOSS } from '../data/packetLoss';
import { useHistory, usePageData } from '../data/PageData';
import { RangeBrush } from '../RangeBrush';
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
  loss: [PACKET_LOSS],
  markers: ['pipeline.markers_with_errors'],
  rate: ['pipeline.input_samples_per_second'],
  files: ['pipeline.files_reconstructed'],
};

/** What style B draws in a preset instead (approved mockup): the load of the program beside the computer's, and the images alone. */
const ANALYTICS_PRESETS: Readonly<Record<string, readonly string[]>> = {
  images: ['pipeline.images_received'],
  host: ['cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent'],
};

/** What style A draws in a preset (approved mockup, task 412): the plots of the box, each with the series that share its axis. */
const MISSION_PANES: Readonly<Record<string, readonly (readonly string[])[]>> = {
  signal: [['pipeline.snr_db', 'pipeline.mer_db'], ['pipeline.signal_level_dbfs']],
  images: [['pipeline.images_received']],
  host: [['cpu.usage_percent', 'memory.used_percent'], ['temperature.cpu_celsius']],
  frames: [['pipeline.frames_decoded'], ['pipeline.rs_octets_corrected']],
};

/** The groups the history of style C offers, in the order of its approved mockup (task 414), and what it draws in one where that differs. */
export const CHAIN_GROUPS: readonly string[] = ['signal', 'packets', 'loss', 'frames', 'markers', 'corrections', 'channel-errors', 'carrier', 'level', 'rate', 'ratio', 'images', 'files', 'host', 'temperature'];
const CHAIN_PRESETS: Readonly<Record<string, readonly string[]>> = {
  frames: ['pipeline.frames_synchronized', 'pipeline.frames_decoded', 'pipeline.vcdus_skipped'],
  images: ['pipeline.images_received', 'pipeline.images_discarded_incomplete'],
  host: ['cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent', 'storage.volume0_used_percent'],
};
/** The group of style C that shows a measurement. */
export function chainGroupOf(series: string): string | undefined {
  return CHAIN_GROUPS.find((group) => (CHAIN_PRESETS[group] ?? CHART_PRESETS[group] ?? []).includes(series));
}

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
/** The same for style A. */
const MISSION_LABELS: Readonly<Record<string, TranslationKey>> = { ...SHORT_LABELS, 'pipeline.images_received': 'mission.imagesShort', 'pipeline.rs_octets_corrected': 'mission.octetsShort' };
/** Charts whose zero says nothing: a surface or a bar from zero would hide what they show. */
const LINE_ONLY: ReadonlySet<string> = new Set(['level', 'ratio', 'storage']);
const LINE_VIEWS: readonly ChartView[] = ['line', 'table'];
/** Most steps style B draws, in bars and in lines. */
const WIDE_BARS = 36;
const WIDE_LINES = 150;
/** Most steps of a line of style A. */
const DENSE_LINES = 240;

/** The series of a box without plots of its own, one plot for each unit. */
function byUnit(sources: readonly ChartSource[]): readonly (readonly string[])[] {
  const units = [...new Set(sources.map((source) => source.unit))];
  return units.map((unit) => sources.filter((source) => source.unit === unit).map((source) => source.name));
}

/** The texts of a box of style A: what its figures are, how it counts, and when the station started. */
function useMissionAbout(preset: string, view: ChartView, names: readonly string[], times: readonly number[], fallback: string) {
  const { t, formatNumber } = useI18n();
  const { monitor } = usePageData();
  const ready = monitor.status === 'ready' ? monitor.snapshot : null;
  const step = times.length > 1 ? Math.round((times.at(-1) ?? 0) - (times.at(-2) ?? 0)) : 60;
  const length = step >= 3_600 ? `${formatNumber(Math.round(step / 3_600))} h` : `${formatNumber(Math.max(1, Math.round(step / 60)))} min`;
  const cores = ready?.measurements.filter((entry) => /^cpu\.core\d+_percent$/.test(entry.name)).length ?? 0;
  const model = ready?.measurements.find((entry) => entry.name === 'general.hardware_model')?.value;
  const uptime = monitor.status === 'ready' ? liveValueOf(monitor.measurement('general.uptime')) : null;
  const host = [typeof model === 'string' ? model : null, cores > 0 ? t('mission.about.cores', { count: cores }) : null].filter((part) => part !== null).join(', ');
  const known = SUBTITLES[preset];
  const text =
    preset === 'signal' ? t('mission.about.signal') : preset === 'packets' ? t('mission.about.packets') : preset === 'frames' ? t('mission.about.frames') : preset === 'images' ? t('mission.imagesEach', { step: length }) : preset === 'host' && host !== '' ? host : known === undefined ? fallback : t(known);
  const levels = names.some(isLevel) && (view === 'bars' || view === 'area');
  // The start moves by a second with the clock of each snapshot: whole minutes keep the plot.
  const started = ready === null || uptime === null ? null : Math.round((Date.parse(ready.time) / 1000 - uptime) / 60) * 60;
  return {
    subtitle: [text, ...(levels ? [t(view === 'bars' ? 'mission.about.bars' : 'mission.about.bands')] : [])].filter((part) => part !== '').join('. '),
    images: t('mission.imagesPer', { step: length }),
    each: t('analytics.eachMinute'),
    started,
  };
}

export function seriesOf(options: WidgetProps['options'], look: DashboardLook = 'story'): readonly string[] {
  const chart = String(options['chart'] ?? 'signal');
  if (chart === 'custom') {
    const own = options['series'];
    return Array.isArray(own) ? (own as readonly string[]) : [];
  }
  return (look === 'analytics' ? ANALYTICS_PRESETS[chart] : look === 'mission' ? MISSION_PANES[chart]?.flat() : look === 'chain' ? CHAIN_PRESETS[chart] : undefined) ?? CHART_PRESETS[chart] ?? [];
}

function viewOf(value: unknown): ChartView {
  return CHART_VIEWS.find((view) => view === value) ?? 'line';
}

function Chart({ id, names, options, catalogue, chooser }: { readonly id: string; readonly names: readonly string[]; readonly options: WidgetProps['options']; readonly catalogue: ReadyCatalogue; readonly chooser?: ReactNode }) {
  const { t, formatNumber } = useI18n();
  const look = useDashboardLook();
  const analytics = look === 'analytics';
  // Styles A and C draw the same plots; style C has its own colours, header and overview.
  const chain = look === 'chain';
  const mission = look === 'mission' || chain;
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
        const short = analytics ? SHORT_LABELS[name] : mission ? MISSION_LABELS[name] : undefined;
        return { name, label: short === undefined ? labelOf(name) : t(short), unit: info?.unit ?? answer?.unit ?? '', kind: info?.kind ?? null, history: answer };
      }),
    [names, catalogue, shown.series, labelOf, analytics, mission, t],
  );

  const stepSeconds = shown.stepSeconds ?? 60;
  // A chart of counters only is drawn per minute, whatever the step, and says so beside its title; a mixed one names the increase on each series.
  // The images of style B are counted in each step instead.
  const counted = (analytics || mission) && preset === 'images';
  const counters = !counted && kept.length > 0 && kept.every((name) => catalogue.byName.get(name)?.kind === 'counter');
  const units = [...new Set(sources.filter((source) => source.kind !== null).map((source) => unitSymbol(source.unit)))];
  const unitText = counters ? t('charts.perMinute') : units.length === 1 ? (units[0] ?? '') : '';
  // A zoomed window of style A shows finer steps: as many of them as the whole range did.
  const closer = zoom === null ? 1 : Math.max(1, Math.ceil(RANGE_SECONDS[range] / Math.max(1, zoom[1] - zoom[0])));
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
        ...(analytics ? { colors: ANALYTICS_COLORS, patterns: true } : mission ? { colors: chain ? CHAIN_COLORS : MISSION_COLORS } : {}),
      });
      if (mission) return view === 'table' && !counted ? full : widerSteps(full, counted ? IMAGE_STEPS[range] : (view === 'bars' ? WIDE_BARS : DENSE_LINES) * closer, counted);
      return analytics && view !== 'table' ? widerSteps(full, view === 'bars' || counted ? WIDE_BARS : WIDE_LINES, counted) : full;
    },
    [sources, view, compare, range, stepSeconds, live, hidden, t, counters, counted, analytics, mission, chain, closer],
  );
  const panes = useMemo(() => (mission && view !== 'table' ? panesOf(model, (chain ? undefined : MISSION_PANES[preset]) ?? byUnit(sources), view, shown.series) : []), [mission, chain, model, preset, sources, view, shown.series]);
  const about = useMissionAbout(preset, view, names, model.times, mission ? unitText : '');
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
      {...(mission
        ? {
            mission: {
              subtitle: chain ? '' : about.subtitle,
              panes,
              after: counters ? about.each : '',
              started: about.started,
              paneText: (pane, of) => {
                if (counted) return about.images;
                const entry = sources.find((source) => source.name === pane.names[0]);
                const unit = counters ? t('mission.perMinute') : unitSymbol(entry?.unit ?? '');
                if (of > 1 && pane.names.length === 1) return [entry?.label ?? '', unit].filter((part) => part !== '').join(', ');
                return counters && preset === 'packets' ? t('mission.packetsPerMinute') : unit;
              },
            },
          }
        : {})}
      {...(chain
        ? {
            chain: {
              chooser,
              under: (
                <>
                  {kept[0] !== undefined && synced && <RangeBrush settings={settings} series={kept[0]} marks={null} height={36} top={6} axis />}
                  <div className="history-foot">
                    <span>{zoom === null ? t('chain.history.hint') : t('dashboardHeader.zoomed', { from: moment(zoom[0]), to: moment(zoom[1]) })}</span>
                    {zoom !== null && (
                      <Button
                        onClick={() => {
                          setZoom(null);
                        }}
                      >
                        {t('charts.zoom.reset')}
                      </Button>
                    )}
                  </div>
                </>
              ),
            },
          }
        : {})}
      loading={shown.status === 'loading'}
    />
  );
}

const moment = (time: number) => new Date(time * 1000).toISOString().slice(5, 16).replace('T', ' ');

/** The history of style C (task 414): one chart, and the group of measurements it shows is chosen above it or asked for by a key figure. */
function ChainHistory({ id, options, catalogue }: { readonly id: string; readonly options: WidgetProps['options']; readonly catalogue: ReadyCatalogue }) {
  const { t } = useI18n();
  const actions = usePageActions();
  const { asked, setHasHistory } = usePageData();
  const box = useRef<HTMLDivElement>(null);
  const own = options['chart'] === 'custom';
  const [group, setGroup] = useState(String(options['chart'] ?? 'signal'));
  const [seen, setSeen] = useState(asked);
  if (seen !== asked) {
    setSeen(asked);
    const wanted = asked === null ? undefined : chainGroupOf(asked.series);
    if (wanted !== undefined) setGroup(wanted);
  }
  useEffect(() => {
    setHasHistory(true);
    return () => {
      setHasHistory(false);
    };
  }, [setHasHistory]);
  const answered = useRef(asked);
  useEffect(() => {
    if (asked === answered.current) return;
    answered.current = asked;
    box.current?.closest('.widget')?.scrollIntoView({ block: 'center' });
  }, [asked]);
  const shown = useMemo(() => ({ ...options, chart: group, ...(group === options['chart'] ? {} : { hiddenSeries: [] }) }), [options, group]);
  const names = useMemo(() => seriesOf(shown, 'chain'), [shown]);
  const groups = own || group === 'custom' ? [...CHAIN_GROUPS, 'custom'] : CHAIN_GROUPS.includes(group) ? CHAIN_GROUPS : [...CHAIN_GROUPS, group];
  const chooser = (
    <Select
      aria-label={t('chain.history.choose')}
      value={group}
      onChange={(event) => {
        setGroup(event.target.value);
        actions?.saveOptions(id, { chart: event.target.value, hiddenSeries: [] });
      }}
    >
      {groups.map((entry) => (
        <option key={entry} value={entry}>
          {t((CHAIN_GROUPS.includes(entry) ? `chain.group.${entry}` : `widgets.options.choice.${entry}`) as TranslationKey)}
        </option>
      ))}
    </Select>
  );
  return (
    <div ref={box} className="history-box">
      <Chart key={group} id={id} names={names} options={shown} catalogue={catalogue} chooser={chooser} />
    </div>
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
        look === 'chain' && names.length > 0 ? (
          <ChainHistory id={id} options={options} catalogue={catalogue} />
        ) : names.length === 0 ? (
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
