// SPDX-License-Identifier: GPL-3.0-or-later

import type { DashboardPreset } from '../../shared/preferences';
import type { DashboardStyleDefinition, PageLayout, WidgetInstance } from '../../shared/widgets/types';

/**
 * The four dashboard styles as data (ADR-044 decision 1). Their default layouts are, for now, the four blocks of the
 * dashboard of before the ADR drawn by the first widgets (`metric-table` and `computer-health`); the full layouts of
 * docs/frontend/dashboard-styles.md#default-layouts arrive with the tasks of each style (410, 411, 412, 414), which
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

/**
 * `widgets-story`, in the order of the story: what is happening now, what was received, how the station is doing
 * (docs/frontend/dashboard-styles.md#default-layouts). `quick-actions` waits for the pins of the new menu (task 415).
 */
const STORY_OWNER = page(
  [STORY, 0, 0, 8, 6],
  [NOTICES, 8, 0, 4, 6],
  [STRIP, 0, 6, 12, 5],
  [TIMELINE, 0, 11, 8, 4],
  [EVENTS, 8, 11, 4, 4],
  [card('card-mer', 'pipeline.mer_db'), 0, 15, 3, 3],
  [card('card-images', 'pipeline.images_received'), 3, 15, 3, 3],
  [card('card-ratio', 'pipeline.processing_ratio_percent'), 6, 15, 3, 3],
  [card('card-lost', 'pipeline.packets_lost'), 9, 15, 3, 3],
  [chart('chart-signal', 'signal'), 0, 18, 8, 8],
  [HEALTH, 8, 18, 4, 8],
  [chart('chart-packets', 'packets'), 0, 26, 6, 6],
  [chart('chart-images', 'images'), 6, 26, 6, 6],
);
const STORY_OPERATOR = page(
  [card('card-mer', 'pipeline.mer_db'), 0, 0, 3, 3],
  [card('card-level', 'pipeline.signal_level_dbfs'), 3, 0, 3, 3],
  [card('card-errors', 'pipeline.channel_error_rate_percent'), 6, 0, 3, 3],
  [card('card-carrier', 'pipeline.carrier_offset_hz'), 9, 0, 3, 3],
  [chart('chart-signal', 'signal'), 0, 3, 8, 6],
  [EVENTS, 8, 3, 4, 6],
  [chart('chart-packets', 'packets'), 0, 9, 6, 6],
  [chart('chart-level', 'level'), 6, 9, 6, 6],
  [TIMELINE, 0, 15, 8, 4],
  [NOTICES, 8, 15, 4, 4],
  [card('card-rate', 'pipeline.input_samples_per_second'), 0, 19, 3, 3],
  [card('card-decoding', 'pipeline.decoding_errors'), 3, 19, 3, 3],
  [card('card-rs', 'pipeline.rs_octets_corrected'), 6, 19, 3, 3],
  [card('card-frames', 'pipeline.frames_decoded'), 9, 19, 3, 3],
  [RECEIVER, 0, 22, 6, 6],
  [HEALTH, 6, 22, 6, 6],
);
const STORY_MINIMAL = page([STORY, 0, 0, 8, 6], [NOTICES, 8, 0, 4, 6], [TIMELINE, 0, 6, 12, 4]);

const SINGLE_PAGE_PRESETS: Record<DashboardPreset, Record<string, PageLayout>> = {
  owner: { main: MAIN_OWNER },
  operator: { main: MAIN_OPERATOR },
  minimal: { main: MAIN_MINIMAL },
};

const ANALYTICS_OWNER: Record<string, PageLayout> = {
  overview: page([GENERAL, 0, 0, 6, 7], [HEALTH, 6, 0, 6, 7]),
  sdr: page([RECEIVER, 0, 0, 12, 6]),
  processing: page([PROCESSING, 0, 0, 12, 6]),
  system: page([HEALTH, 0, 0, 6, 7], [GENERAL, 6, 0, 6, 7]),
};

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
    presets: { owner: ANALYTICS_OWNER, operator: ANALYTICS_OWNER, minimal: { overview: ANALYTICS_OWNER['overview'] as PageLayout } },
  },
  'mission-control': {
    id: 'mission-control',
    titleKey: 'preferences.dashboardStyle.value.mission-control',
    pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
    defaultDensity: 'compact',
    presets: SINGLE_PAGE_PRESETS,
  },
  'signal-chain': {
    id: 'signal-chain',
    titleKey: 'preferences.dashboardStyle.value.signal-chain',
    pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
    defaultDensity: 'comfortable',
    presets: SINGLE_PAGE_PRESETS,
  },
};
