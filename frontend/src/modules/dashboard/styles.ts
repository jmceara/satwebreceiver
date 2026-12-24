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
    presets: SINGLE_PAGE_PRESETS,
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
