// SPDX-License-Identifier: GPL-3.0-or-later

import type { DashboardLook } from '../../shared/widgets/look';
import type { Permission } from '../../app/permissionCatalog';
import type { TranslationKey } from '../../i18n/catalog';
import { labelKeyOf } from '../../shared/charts/seriesLabel';
import { PACKET_LOSS } from './data/packetLoss';
import { createRegistry, sizesFor } from '../../shared/widgets/registry';
import type { OptionField, WidgetAvailability, WidgetCategory, WidgetDefinition, WidgetOptions, WidgetProps } from '../../shared/widgets/types';
import type { ComponentType } from 'react';

/**
 * The widget catalogue of the dashboard (ADR-044 decision 3; the table of
 * docs/frontend/dashboard-styles.md#widget-catalogue). Task 408 delivers the engine and registers every type with
 * its sizes, options and permission; the content of a type arrives with the task that owns it (409 to 414) and until
 * then the type is `notImplemented` and shows the standard state. Task 410 added `station-story`, `reception-timeline` and `notices`;
 * the owner correction of 2026-12-24 added `quick-actions`. `metric-table` (the groups of the dashboard of before)
 * and `computer-health` draw real data; task 409 added the number card, the time-series chart, the gauge, *All metrics*, the image
 * strip, the event log, the health summary and the spectrum.
 */

type Component = ComponentType<WidgetProps<never>>;
type Loader = () => Promise<{ default: Component }>;

/** A type that is not implemented has no component: the engine draws its standard state and never loads it. */
const NOT_DRAWN: Loader = () => Promise.reject(new Error('A widget that is not implemented has no component'));

interface Spec {
  readonly type: string;
  readonly name: string;
  readonly category: WidgetCategory;
  readonly permission: Permission | null;
  readonly size: readonly [w: number, h: number, minW: number, minH: number];
  readonly options?: readonly OptionField[];
  readonly instanceTitle?: (options: WidgetOptions, look: DashboardLook) => TranslationKey | null;
  readonly sources: readonly string[];
  readonly multiple: boolean;
  /** Smallest height on a phone and on a tablet, when it is not the one of the computer (a row grows with its content). */
  readonly phoneH?: number;
  readonly tabletH?: number;
  readonly instanceName?: (options: WidgetOptions) => string;
  readonly frame?: 'titled' | 'bare';
  readonly small?: boolean;
  readonly availability?: WidgetAvailability;
  readonly load?: Loader;
}

function choice(key: string, values: readonly string[], fallback: string): OptionField {
  return {
    kind: 'choice',
    key,
    labelKey: `widgets.options.${key}` as TranslationKey,
    default: fallback,
    choices: values.map((value) => ({
      value,
      labelKey: `widgets.options.choice.${value.replace(/-([a-z])/g, (_, letter: string) => letter.toUpperCase())}` as TranslationKey,
    })),
  };
}

/** The title of a table is the name of the block of the dashboard of before that the group continues. */
const GROUP_TITLES: Readonly<Record<string, TranslationKey>> = {
  general: 'dashboard.generalTitle',
  resources: 'dashboard.resourcesTitle',
  receiver: 'dashboard.sdrTitle',
  processing: 'dashboard.processingTitle',
  losses: 'dashboard.lossesTitle',
  disk: 'dashboard.diskTitle',
  path: 'analytics.title.path',
};

const CHARTS = ['signal', 'packets', 'images', 'host', 'temperature', 'storage', 'level', 'carrier', 'channel-errors', 'corrections', 'frames', 'reassembly', 'ratio', 'loss', 'markers', 'rate', 'files', 'custom'];

/** The title of a chart is the name of the chart choice, so a page of three charts has three titles. */
const CHART_TITLES: Readonly<Record<string, TranslationKey>> = Object.fromEntries(
  CHARTS.filter((chart) => chart !== 'custom').map((chart) => [chart, `widgets.options.choice.${chart.replace(/-([a-z])/g, (_, letter: string) => letter.toUpperCase())}` as TranslationKey]),
);

/** The titles of the approved mockup of style B, where they differ. */
const ANALYTICS_GROUP_TITLES: Readonly<Record<string, TranslationKey>> = {
  general: 'analytics.title.station',
  receiver: 'analytics.title.receiver',
  processing: 'analytics.title.pipeline',
  losses: 'analytics.title.losses',
  disk: 'analytics.title.disk',
};
const ANALYTICS_CHART_TITLES: Readonly<Record<string, TranslationKey>> = {
  packets: 'analytics.title.packets',
  images: 'analytics.title.images',
  host: 'analytics.title.host',
  temperature: 'analytics.title.temperature',
  storage: 'analytics.title.storage',
  'channel-errors': 'analytics.title.channelErrors',
  corrections: 'analytics.title.corrections',
};

/** The titles of the approved mockup of style A, where they differ. */
const MISSION_CHART_TITLES: Readonly<Record<string, TranslationKey>> = {
  signal: 'mission.title.signal',
  packets: 'mission.title.packets',
  images: 'mission.title.images',
  host: 'mission.title.host',
  frames: 'mission.title.frames',
};
const CHART_TITLES_OF: Readonly<Record<DashboardLook, Readonly<Record<string, TranslationKey>>>> = { story: {}, analytics: ANALYTICS_CHART_TITLES, mission: MISSION_CHART_TITLES, chain: Object.fromEntries(CHARTS.map((chart): [string, TranslationKey] => [chart, 'chain.title.history'])) };

/** A title of the approved mockup of style C, where it differs. */
const chainTitle = (key: TranslationKey): Pick<Spec, 'instanceTitle'> => ({ instanceTitle: (_options, look) => (look === 'chain' ? key : null) });

/** A card and a dial are titled by their measurement; one without a translation is titled by its own name. */
const SERIES_TITLE: Pick<Spec, 'instanceTitle' | 'instanceName'> = {
  instanceTitle: (options, look) => (look === 'analytics' && options['series'] === 'pipeline.snr_db' ? 'analytics.title.snr' : (labelKeyOf(String(options['series'])) as TranslationKey)),
  instanceName: (options) => String(options['series']),
};

/** The figures of the strip of style A, in the order of its approved mockup. */
const KEY_FIGURES: readonly string[] = [
  'pipeline.snr_db', 'pipeline.mer_db', 'pipeline.signal_level_dbfs', PACKET_LOSS, 'pipeline.images_received', 'cpu.usage_percent', 'memory.used_percent', 'temperature.cpu_celsius',
];

const SERIES: OptionField = { kind: 'series', key: 'series', labelKey: 'widgets.options.series', default: 'pipeline.mer_db' };


const SPECS: readonly Spec[] = [
  { type: 'station-story', name: 'stationStory', category: 'status', permission: null, size: [8, 7, 4, 5], sources: ['products.indexed', 'pipelines.state', 'system.status', 'monitor.snapshot'], multiple: false, frame: 'bare', availability: 'available', load: () => import('./widgets/StationStoryWidget') },
  { type: 'number-card', name: 'numberCard', category: 'status', permission: 'monitor.view', size: [3, 3, 2, 3], options: [SERIES], ...SERIES_TITLE, small: true, sources: ['monitor.snapshot', 'metrics.history'], multiple: true, availability: 'available', load: () => import('./widgets/NumberCardWidget') },
  {
    type: 'time-series', name: 'timeSeries', category: 'charts', permission: 'monitor.view', size: [8, 6, 4, 5],
    options: [
      choice('chart', CHARTS, 'signal'),
      choice('kind', ['line', 'area', 'bars', 'table'], 'line'),
      { kind: 'seriesList', key: 'series', labelKey: 'widgets.options.series', max: 8, default: [] },
      { kind: 'seriesList', key: 'hiddenSeries', labelKey: 'widgets.options.hiddenSeries', max: 8, default: [] },
    ],
    instanceTitle: (options, look) => CHART_TITLES_OF[look][String(options['chart'])] ?? CHART_TITLES[String(options['chart'])] ?? null,
    sources: ['metrics.history', 'monitor.snapshot'], multiple: true, availability: 'available', load: () => import('./widgets/TimeSeriesWidget'),
  },
  { type: 'reception-timeline', name: 'receptionTimeline', category: 'images', permission: 'monitor.view', size: [8, 7, 4, 4], sources: ['metrics.history'], multiple: false, tabletH: 5, phoneH: 5, availability: 'available', load: () => import('./widgets/ReceptionTimelineWidget') },
  { type: 'gauge', name: 'gauge', category: 'status', permission: 'monitor.view', size: [3, 4, 2, 3], options: [{ ...SERIES, default: 'cpu.usage_percent' }], ...SERIES_TITLE, small: true, sources: ['monitor.snapshot', 'metrics.history'], multiple: true, availability: 'available', load: () => import('./widgets/GaugeWidget') },
  { type: 'computer-health', name: 'computerHealth', ...chainTitle('chain.title.station'), category: 'system', permission: 'monitor.view', size: [4, 7, 3, 4], sources: ['monitor.snapshot'], multiple: false, tabletH: 4, phoneH: 4, availability: 'available', load: () => import('./widgets/ComputerHealthWidget') },
  { type: 'health-summary', name: 'healthSummary', category: 'status', permission: 'monitor.view', size: [12, 5, 4, 4], sources: ['metrics.history', 'monitor.snapshot'], multiple: false, phoneH: 10, availability: 'available', load: () => import('./widgets/HealthSummaryWidget') },
  { type: 'pipeline-steps', name: 'pipelineSteps', category: 'signal', permission: 'pipelines.view', size: [12, 3, 6, 3], phoneH: 7, instanceTitle: (_options, look) => (look === 'mission' ? 'mission.title.steps' : null), tabletH: 5, sources: ['pipelines.state', 'monitor.snapshot', 'sdr.status'], multiple: false, availability: 'available', load: () => import('./widgets/PipelineStepsWidget') },
  { type: 'status-strip', name: 'statusStrip', category: 'status', permission: null, size: [12, 2, 6, 2], sources: ['system.status', 'pipelines.state', 'products.indexed', 'alerts.events'], multiple: false, frame: 'bare', availability: 'available', load: () => import('./widgets/StatusStripWidget') },
  {
    type: 'key-figures', name: 'keyFigures', category: 'status', permission: 'monitor.view', size: [12, 2, 6, 2], frame: 'bare',
    options: [{ kind: 'seriesList', key: 'series', labelKey: 'widgets.options.series', max: 10, default: KEY_FIGURES }],
    sources: ['monitor.snapshot', 'metrics.history'], multiple: false, availability: 'available', load: () => import('./widgets/KeyFiguresWidget'),
  },
  {
    type: 'metric-table', name: 'metricTable', category: 'system', permission: 'monitor.view', size: [6, 6, 3, 4],
    options: [choice('group', ['general', 'resources', 'receiver', 'processing', 'losses', 'disk', 'path'], 'general')],
    instanceTitle: (options, look) => (look === 'analytics' ? ANALYTICS_GROUP_TITLES[String(options['group'])] : undefined) ?? GROUP_TITLES[String(options['group'])] ?? null,
    sources: ['monitor.snapshot', 'sdr.status', 'system.info'], multiple: true, availability: 'available',
    load: () => import('./widgets/MetricTableWidget'),
  },
  { type: 'all-metrics', name: 'allMetrics', category: 'system', permission: 'monitor.view', size: [12, 2, 6, 2], sources: ['monitor.snapshot', 'metrics.history'], multiple: false, frame: 'bare', availability: 'available', load: () => import('./widgets/AllMetricsWidget') },
  { type: 'image-strip', name: 'imageStrip', ...chainTitle('chain.title.images'), category: 'images', permission: 'images.view', size: [12, 5, 4, 4], sources: ['products.index', 'products.indexed'], multiple: false, availability: 'available', load: () => import('./widgets/ImageStripWidget') },
  { type: 'notices', name: 'notices', category: 'events', permission: 'alerts.view', size: [4, 7, 3, 3], tabletH: 4, phoneH: 4, sources: ['alerts.events'], multiple: false, availability: 'available', load: () => import('./widgets/NoticesWidget') },
  {
    type: 'event-log', name: 'eventLog', category: 'events', permission: null, size: [6, 6, 3, 4], phoneH: 5, instanceTitle: (_options, look) => (look === 'mission' ? 'mission.title.events' : null),
    options: [choice('level', ['all', 'warning', 'error'], 'all')], sources: ['alerts.events', 'receptions.history'], multiple: false, availability: 'available', load: () => import('./widgets/EventLogWidget'),
  },
  { type: 'quick-actions', name: 'quickActions', category: 'status', permission: null, size: [4, 6, 3, 3], tabletH: 3, phoneH: 4, sources: ['pipelines.state', 'sdr.devices'], multiple: false, availability: 'available', load: () => import('./widgets/QuickActionsWidget') },
  {
    type: 'spectrum', name: 'spectrum', ...chainTitle('chain.title.spectrum'), category: 'signal', permission: 'spectrum.view', size: [8, 8, 4, 6],
    options: [choice('view', ['trace', 'trace-waterfall', 'peak-hold'], 'trace-waterfall')], sources: ['spectrum.frames', 'sdr.devices'], multiple: false, availability: 'available', load: () => import('./widgets/SpectrumWidget'),
  },
  {
    type: 'constellation', name: 'constellation', category: 'signal', permission: 'pipelines.view', size: [4, 8, 3, 5],
    options: [choice('view', ['points', 'eye'], 'points')], sources: ['pipelines.constellation', 'pipelines.eye'], multiple: false, availability: 'available', load: () => import('./widgets/ConstellationWidget'),
  },
  { type: 'signal-chain', name: 'signalChain', category: 'signal', permission: 'pipelines.view', size: [12, 12, 6, 8], sources: ['pipelines.chain', 'monitor.snapshot', 'metrics.history', 'sdr.status'], multiple: false, availability: 'available', load: () => import('./widgets/SignalChainWidget') },
  { type: 'stage-detail', name: 'stageDetail', category: 'signal', permission: 'pipelines.view', size: [12, 5, 4, 4], phoneH: 10, sources: ['pipelines.chain', 'monitor.snapshot', 'metrics.history', 'sdr.status'], multiple: false, availability: 'available', load: () => import('./widgets/StageDetailWidget') },
  { type: 'signal-gauges', name: 'signalGauges', category: 'signal', permission: 'monitor.view', size: [4, 8, 3, 5], phoneH: 7, sources: ['monitor.snapshot', 'metrics.history'], multiple: false, availability: 'available', load: () => import('./widgets/SignalGaugesWidget') },
  {
    type: 'loss-log', name: 'lossLog', ...chainTitle('chain.title.losses'), category: 'signal', permission: 'pipelines.view', size: [6, 6, 4, 4],
    options: [choice('filter', ['all', 'lost', 'on-purpose'], 'all')], sources: ['pipelines.chain'], multiple: false, availability: 'available', load: () => import('./widgets/LossLogWidget'),
  },
];

function definitionOf(spec: Spec): WidgetDefinition<never> {
  const availability = spec.availability ?? 'notImplemented';
  const [w, h, minW, minH] = spec.size;
  return {
    type: spec.type,
    version: 1,
    titleKey: `widgets.types.${spec.name}.title` as TranslationKey,
    descriptionKey: `widgets.types.${spec.name}.description` as TranslationKey,
    category: spec.category,
    permission: spec.permission,
    sizes: sizesFor(w, h, minW, minH, spec.phoneH, spec.tabletH),
    options: spec.options ?? [],
    sources: spec.sources,
    ...(spec.instanceTitle === undefined ? {} : { instanceTitle: spec.instanceTitle }),
    ...(spec.instanceName === undefined ? {} : { instanceName: spec.instanceName }),
    frame: spec.frame ?? 'titled',
    small: spec.small ?? false,
    availability: () => availability,
    multiple: spec.multiple,
    load: spec.load ?? NOT_DRAWN,
  };
}

/** Every widget type of the product. */
export const WIDGET_REGISTRY = createRegistry(SPECS.map(definitionOf));
