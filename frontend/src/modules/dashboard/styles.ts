// SPDX-License-Identifier: GPL-3.0-or-later

import type { DashboardPreset } from '../../shared/preferences';
import { PACKET_LOSS } from './data/packetLoss';
import type { DashboardStyleDefinition, PageLayout, WidgetInstance } from '../../shared/widgets/types';

/**
 * The four dashboard styles as data (ADR-044 decision 1). Their default layouts are, for now, the four blocks of the
 * dashboard of before the ADR drawn by the first widgets (`metric-table` and `computer-health`); the full layouts of
 * docs/frontend/dashboard-styles.md#default-layouts arrive with the tasks of each style (414), which
 * replace the pages and presets below. Instance identifiers of shipped layouts are fixed.
 */

const GENERAL: WidgetInstance = { id: 'general', type: 'metric-table', version: 1, options: { group: 'general' } };
const RECEIVER: WidgetInstance = { id: 'receiver', type: 'metric-table', version: 1, options: { group: 'receiver' } };
const PROCESSING: WidgetInstance = { id: 'processing', type: 'metric-table', version: 1, options: { group: 'processing' } };
const HEALTH: WidgetInstance = { id: 'health', type: 'computer-health', version: 1, options: {} };

function page(...rows: readonly (readonly [WidgetInstance, number, number, number, number])[]): PageLayout {
  return {
    widgets: rows.map(([instance]) => instance),
    grids: { pc: rows.map(([instance, x, y, w, h]) => ({ id: instance.id, x, y, w, h })), tablet: null, phone: null },
  };
}

const MAIN_OWNER = page([GENERAL, 0, 0, 6, 7], [HEALTH, 6, 0, 6, 7], [RECEIVER, 0, 7, 6, 6], [PROCESSING, 6, 7, 6, 6]);
const MAIN_OPERATOR = page([RECEIVER, 0, 0, 6, 7], [HEALTH, 6, 0, 6, 7], [PROCESSING, 0, 7, 12, 6]);
const MAIN_MINIMAL = page([GENERAL, 0, 0, 6, 7], [HEALTH, 6, 0, 6, 7]);

function card(id: string, series: string): WidgetInstance {
  return { id, type: 'number-card', version: 1, options: { series } };
}
function chart(id: string, name: string): WidgetInstance {
  return { id, type: 'time-series', version: 1, options: { chart: name } };
}
const STORY: WidgetInstance = { id: 'story', type: 'station-story', version: 1, options: {} };
const NOTICES: WidgetInstance = { id: 'notices', type: 'notices', version: 1, options: {} };
const STRIP: WidgetInstance = { id: 'images', type: 'image-strip', version: 1, options: {} };
const TIMELINE: WidgetInstance = { id: 'timeline', type: 'reception-timeline', version: 1, options: {} };
const EVENTS: WidgetInstance = { id: 'events', type: 'event-log', version: 1, options: {} };

const ACTIONS: WidgetInstance = { id: 'actions', type: 'quick-actions', version: 1, options: {} };
const METRICS: WidgetInstance = { id: 'metrics', type: 'all-metrics', version: 1, options: {} };

/**
 * `widgets-story`, in the order and the proportions of the approved mockup (docs/frontend/dashboard-styles.md#default-layouts). The
 * heights are minimums: a row grows with its content.
 */
const STORY_OWNER = page(
  [STORY, 0, 0, 8, 7],
  [HEALTH, 8, 0, 4, 7],
  [card('card-snr', 'pipeline.snr_db'), 0, 7, 3, 3],
  [card('card-images', 'pipeline.images_received'), 3, 7, 3, 3],
  [card('card-ratio', 'pipeline.processing_ratio_percent'), 6, 7, 3, 3],
  [card('card-lost', 'pipeline.packets_lost'), 9, 7, 3, 3],
  [TIMELINE, 0, 10, 8, 7],
  [NOTICES, 8, 10, 4, 7],
  [chart('chart-signal', 'signal'), 0, 17, 8, 6],
  [ACTIONS, 8, 17, 4, 6],
  [STRIP, 0, 23, 12, 5],
  [chart('chart-packets', 'packets'), 0, 28, 6, 6],
  [EVENTS, 6, 28, 6, 6],
  [METRICS, 0, 34, 12, 2],
);
const STORY_OPERATOR = page(
  [card('card-snr', 'pipeline.snr_db'), 0, 0, 3, 3],
  [card('card-mer', 'pipeline.mer_db'), 3, 0, 3, 3],
  [card('card-errors', 'pipeline.channel_error_rate_percent'), 6, 0, 3, 3],
  [card('card-carrier', 'pipeline.carrier_offset_hz'), 9, 0, 3, 3],
  [chart('chart-signal', 'signal'), 0, 3, 8, 8],
  [EVENTS, 8, 3, 4, 8],
  [chart('chart-packets', 'packets'), 0, 11, 6, 6],
  [chart('chart-level', 'level'), 6, 11, 6, 6],
  [TIMELINE, 0, 17, 8, 7],
  [NOTICES, 8, 17, 4, 7],
  [card('card-rate', 'pipeline.input_samples_per_second'), 0, 24, 3, 3],
  [card('card-decoding', 'pipeline.decoding_errors'), 3, 24, 3, 3],
  [card('card-rs', 'pipeline.rs_octets_corrected'), 6, 24, 3, 3],
  [card('card-frames', 'pipeline.frames_decoded'), 9, 24, 3, 3],
  [RECEIVER, 0, 27, 6, 6],
  [HEALTH, 6, 27, 6, 6],
  [METRICS, 0, 33, 12, 2],
);
const STORY_MINIMAL = page([STORY, 0, 0, 8, 7], [NOTICES, 8, 0, 4, 7], [TIMELINE, 0, 7, 12, 6]);

const SINGLE_PAGE_PRESETS: Record<DashboardPreset, Record<string, PageLayout>> = {
  owner: { main: MAIN_OWNER },
  operator: { main: MAIN_OPERATOR },
  minimal: { main: MAIN_MINIMAL },
};

function table(id: string, group: string): WidgetInstance {
  return { id, type: 'metric-table', version: 1, options: { group } };
}
function drawn(id: string, name: string, kind: string): WidgetInstance {
  return { id, type: 'time-series', version: 1, options: { chart: name, kind } };
}

/**
 * A page of `clean-analytics` from the rows of its approved mockup. On the tablet the cards stand three in a row, or two when they are
 * four, and everything else takes the full width; the phone follows the computer.
 */
function analyticsPage(...rows: readonly (readonly [WidgetInstance, number, number, number, number])[]): PageLayout {
  const cards = rows.filter(([instance]) => instance.type === 'number-card');
  const across = cards.length % 3 === 0 ? 3 : 2;
  const width = 6 / across;
  const cardRows = Math.ceil(cards.length / across);
  let y = cardRows * 3;
  const tablet = rows.map(([instance, , , , h]) => {
    const card = cards.findIndex(([entry]) => entry === instance);
    if (card >= 0) return { id: instance.id, x: (card % across) * width, y: Math.floor(card / across) * 3, w: width, h: 3 };
    const place = { id: instance.id, x: 0, y, w: 6, h: instance.type === 'metric-table' ? 4 : h };
    y += place.h;
    return place;
  });
  const base = page(...rows);
  return { ...base, grids: { ...base.grids, tablet } };
}

/** `clean-analytics`: the four pages of the approved mockup (docs/frontend/dashboard-styles.md#default-layouts). */
const ANALYTICS_OVERVIEW = analyticsPage(
  [card('card-snr', 'pipeline.snr_db'), 0, 0, 2, 3],
  [card('card-loss', PACKET_LOSS), 2, 0, 2, 3],
  [card('card-images', 'pipeline.images_received'), 4, 0, 2, 3],
  [card('card-ratio', 'pipeline.processing_ratio_percent'), 6, 0, 2, 3],
  [card('card-cpu', 'cpu.usage_percent'), 8, 0, 2, 3],
  [card('card-temperature', 'temperature.cpu_celsius'), 10, 0, 2, 3],
  [drawn('chart-packets', 'packets', 'area'), 0, 3, 8, 6],
  [table('path', 'path'), 8, 3, 4, 6],
  [drawn('chart-signal', 'signal', 'line'), 0, 9, 6, 6],
  [drawn('chart-images', 'images', 'bars'), 6, 9, 6, 6],
  [drawn('chart-host', 'host', 'line'), 0, 15, 12, 6],
  [METRICS, 0, 21, 12, 2],
);
const ANALYTICS_MINIMAL = analyticsPage(
  [card('card-snr', 'pipeline.snr_db'), 0, 0, 3, 3],
  [card('card-loss', PACKET_LOSS), 3, 0, 3, 3],
  [card('card-images', 'pipeline.images_received'), 6, 0, 3, 3],
  [card('card-temperature', 'temperature.cpu_celsius'), 9, 0, 3, 3],
  [drawn('chart-packets', 'packets', 'area'), 0, 3, 8, 6],
  [table('path', 'path'), 8, 3, 4, 6],
);
const ANALYTICS_PAGES: Record<string, PageLayout> = {
  overview: ANALYTICS_OVERVIEW,
  sdr: analyticsPage(
    [card('card-snr', 'pipeline.snr_db'), 0, 0, 3, 3],
    [card('card-level', 'pipeline.signal_level_dbfs'), 3, 0, 3, 3],
    [card('card-sample-loss', 'reception.sample_loss'), 6, 0, 3, 3],
    [card('card-ratio', 'pipeline.processing_ratio_percent'), 9, 0, 3, 3],
    [drawn('chart-level', 'level', 'line'), 0, 3, 8, 6],
    [table('receiver', 'receiver'), 8, 3, 4, 6],
    [drawn('chart-ratio', 'ratio', 'line'), 0, 9, 6, 6],
    [drawn('chart-carrier', 'carrier', 'line'), 6, 9, 6, 6],
    [METRICS, 0, 15, 12, 2],
  ),
  processing: analyticsPage(
    [card('card-loss', PACKET_LOSS), 0, 0, 3, 3],
    [card('card-frames', 'pipeline.frames_decoded'), 3, 0, 3, 3],
    [card('card-files', 'pipeline.files_reconstructed'), 6, 0, 3, 3],
    [card('card-images', 'pipeline.images_received'), 9, 0, 3, 3],
    [drawn('chart-packets', 'packets', 'area'), 0, 3, 8, 6],
    [table('losses', 'losses'), 8, 3, 4, 6],
    [drawn('chart-signal', 'signal', 'line'), 0, 9, 6, 6],
    [drawn('chart-channel-errors', 'channel-errors', 'area'), 6, 9, 6, 6],
    [drawn('chart-corrections', 'corrections', 'bars'), 0, 15, 6, 6],
    [drawn('chart-reassembly', 'reassembly', 'area'), 6, 15, 6, 6],
    [table('pipeline', 'processing'), 0, 21, 4, 6],
    [drawn('chart-images', 'images', 'bars'), 4, 21, 8, 6],
    [METRICS, 0, 27, 12, 2],
  ),
  system: analyticsPage(
    [card('card-cpu', 'cpu.usage_percent'), 0, 0, 3, 3],
    [card('card-memory', 'memory.used_percent'), 3, 0, 3, 3],
    [card('card-temperature', 'temperature.cpu_celsius'), 6, 0, 3, 3],
    [card('card-storage', 'storage.volume0_used_percent'), 9, 0, 3, 3],
    [drawn('chart-host', 'host', 'line'), 0, 3, 8, 6],
    [table('station', 'general'), 8, 3, 4, 6],
    [table('disk', 'disk'), 0, 9, 5, 6],
    [drawn('chart-temperature', 'temperature', 'line'), 5, 9, 7, 6],
    [drawn('chart-storage', 'storage', 'line'), 0, 15, 12, 6],
    [METRICS, 0, 21, 12, 2],
  ),
};

/**
 * `mission-control` from the rows of its approved mockup (docs/frontend/dashboard-styles.md#default-layouts). On the tablet the narrow
 * charts stand in pairs and everything else takes the full width; the phone is one column.
 */
function missionPage(...rows: readonly (readonly [WidgetInstance, number, number, number, number])[]): PageLayout {
  let y = 0;
  let right = false;
  const tablet = rows.map(([instance, , , w, h]) => {
    const half = w === 6 && instance.type === 'time-series';
    const place = { id: instance.id, x: half && right ? 3 : 0, y, w: half ? 3 : 6, h };
    right = half && !right;
    if (!right) y += h;
    return place;
  });
  const base = page(...rows);
  return { ...base, grids: { ...base.grids, tablet } };
}
const STRIP_A: WidgetInstance = { id: 'status', type: 'status-strip', version: 1, options: {} };
const STEPS: WidgetInstance = { id: 'steps', type: 'pipeline-steps', version: 1, options: {} };
function figures(...series: readonly string[]): WidgetInstance {
  return { id: 'figures', type: 'key-figures', version: 1, options: { series } };
}
const MISSION_OWNER = missionPage(
  [STRIP_A, 0, 0, 12, 2],
  [figures('pipeline.snr_db', 'pipeline.mer_db', 'pipeline.signal_level_dbfs', PACKET_LOSS, 'pipeline.images_received', 'cpu.usage_percent', 'memory.used_percent', 'temperature.cpu_celsius'), 0, 2, 12, 2],
  [STEPS, 0, 4, 12, 3],
  [drawn('chart-signal', 'signal', 'line'), 0, 7, 8, 6],
  [EVENTS, 8, 7, 4, 6],
  [drawn('chart-packets', 'packets', 'line'), 0, 13, 6, 6],
  [drawn('chart-images', 'images', 'bars'), 6, 13, 6, 6],
  [drawn('chart-host', 'host', 'line'), 0, 19, 6, 6],
  [drawn('chart-frames', 'frames', 'line'), 6, 19, 6, 6],
  [METRICS, 0, 25, 12, 2],
);
const MISSION_OPERATOR = missionPage(
  [STRIP_A, 0, 0, 12, 2],
  [figures('pipeline.snr_db', 'pipeline.mer_db', 'pipeline.signal_level_dbfs', PACKET_LOSS, 'pipeline.channel_error_rate_percent', 'pipeline.carrier_offset_hz', 'pipeline.sync_losses', 'pipeline.frames_decoded'), 0, 2, 12, 2],
  [STEPS, 0, 4, 12, 3],
  [drawn('chart-signal', 'signal', 'line'), 0, 7, 8, 6],
  [EVENTS, 8, 7, 4, 6],
  [drawn('chart-packets', 'packets', 'line'), 0, 13, 6, 6],
  [drawn('chart-frames', 'frames', 'line'), 6, 13, 6, 6],
  [drawn('chart-channel-errors', 'channel-errors', 'line'), 0, 19, 6, 6],
  [drawn('chart-carrier', 'carrier', 'line'), 6, 19, 6, 6],
  [METRICS, 0, 25, 12, 2],
);
const MISSION_MINIMAL = missionPage(
  [STRIP_A, 0, 0, 12, 2],
  [figures('pipeline.snr_db', PACKET_LOSS, 'pipeline.images_received', 'temperature.cpu_celsius'), 0, 2, 12, 2],
  [drawn('chart-signal', 'signal', 'line'), 0, 4, 8, 6],
  [EVENTS, 8, 4, 4, 6],
);

export const DASHBOARD_STYLES_DATA: Readonly<Record<string, DashboardStyleDefinition>> = {
  'widgets-story': {
    id: 'widgets-story',
    titleKey: 'preferences.dashboardStyle.value.widgets-story',
    pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
    defaultDensity: 'comfortable',
    chrome: { story: true, range: true },
    presets: { owner: { main: STORY_OWNER }, operator: { main: STORY_OPERATOR }, minimal: { main: STORY_MINIMAL } },
  },
  'clean-analytics': {
    id: 'clean-analytics',
    titleKey: 'preferences.dashboardStyle.value.clean-analytics',
    pages: [
      { id: 'overview', titleKey: 'widgets.pages.overview' },
      { id: 'sdr', titleKey: 'widgets.pages.sdr' },
      { id: 'processing', titleKey: 'widgets.pages.processing' },
      { id: 'system', titleKey: 'widgets.pages.system' },
    ],
    defaultDensity: 'comfortable',
    chrome: { analytics: true, range: true },
    presets: { owner: ANALYTICS_PAGES, operator: ANALYTICS_PAGES, minimal: { ...ANALYTICS_PAGES, overview: ANALYTICS_MINIMAL } },
  },
  'mission-control': {
    id: 'mission-control',
    titleKey: 'preferences.dashboardStyle.value.mission-control',
    pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
    defaultDensity: 'compact',
    chrome: { mission: true, range: true, top: ['status-strip', 'key-figures'] },
    presets: { owner: { main: MISSION_OWNER }, operator: { main: MISSION_OPERATOR }, minimal: { main: MISSION_MINIMAL } },
  },
  'signal-chain': {
    id: 'signal-chain',
    titleKey: 'preferences.dashboardStyle.value.signal-chain',
    pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
    defaultDensity: 'comfortable',
    presets: SINGLE_PAGE_PRESETS,
  },
};
