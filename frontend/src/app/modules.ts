// SPDX-License-Identifier: GPL-3.0-or-later

import type { Permission } from './permissionCatalog';
import {
  Activity,
  Archive,
  Bell,
  AudioWaveform,
  ChartLine,
  FileSearch,
  BookOpen,
  Columns2,
  Compass,
  Film,
  History,
  Image,
  Images,
  LayoutDashboard,
  LayoutGrid,
  type LucideIcon,
  Palette,
  Puzzle,
  Radio,
  Satellite,
  ScrollText,
  Settings,
  ShieldCheck,
  Sparkles,
  Workflow,
} from 'lucide-react';

import type { TranslationKey } from '../i18n/catalog';
import { shownIn, type InterfaceMode } from '../shared/interfaceMode/interfaceMode';
import { MODULE_MODES, type ModuleId } from '../shared/interfaceMode/registry';

/**
 * The module registry: the only source of the menu, the routes, the breadcrumb and the page titles.
 * To add or deliver a module, change its entry here (docs/modules/frontend.md).
 */

export type GroupId = 'top' | 'reception' | 'processing' | 'images' | 'system';
export type Accent = 'info' | 'success' | 'attention' | 'identity';

export interface ModuleGroup {
  readonly id: GroupId;
  /** Catalog key of the group name; the top level has none. */
  readonly labelKey: TranslationKey | null;
  /** Color of the icons of the group (a semantic accent of the theme). */
  readonly accent: Accent;
}

export const GROUPS: readonly ModuleGroup[] = [
  { id: 'top', labelKey: null, accent: 'info' },
  { id: 'reception', labelKey: 'groups.reception', accent: 'success' },
  { id: 'processing', labelKey: 'groups.processing', accent: 'attention' },
  { id: 'images', labelKey: 'groups.images', accent: 'info' },
  { id: 'system', labelKey: 'groups.system', accent: 'identity' },
];

/** Standard states (docs/frontend/navigation.md); the name is the key of the `states` group. */
export type ModuleState =
  | 'available'
  | 'running'
  | 'stopped'
  | 'initializing'
  | 'warning'
  | 'error'
  | 'notImplemented'
  | 'unsupported';

export interface ModuleEntry {
  /** Stable identifier; it must have a mode in the mode registry (`shared/interfaceMode/registry.ts`). */
  readonly id: ModuleId;
  /** Route path: lowercase English, hyphen-separated, stable once published. */
  readonly path: string;
  readonly labelKey: TranslationKey;
  readonly icon: LucideIcon;
  readonly group: GroupId;
  /** Position inside the group. */
  readonly order: number;
  /**
   * Permission needed to see and open the module (`docs/security/authorization.md#menu`); `null` for a
   * module anyone may open.
   */
  readonly permission: Permission | null;
  /** Provisional constant: later tasks replace it with the real state of the module. */
  readonly state: ModuleState;
  /** Whether the module has its own menu item (it keeps its route either way). */
  readonly inMenu: boolean;
  /**
   * The interface mode the module belongs to, from the mode registry: an advanced module is not in
   * the menu of the Simple mode, and its address opens it under the *Advanced screen* banner.
   */
  readonly mode: InterfaceMode;
  /**
   * A collection screen (ADR-038): its route takes an optional item and section,
   * `/<module>/<item>/<section>`.
   */
  readonly collection: boolean;
  /**
   * A module whose tabs have addresses (ADR-038 Amendment 2): `/<module>/<tab>`, the first tab at
   * `/<module>`, and a collection tab takes its item and section after the tab.
   */
  readonly tabbed: boolean;
}

function entry(
  id: ModuleId,
  path: string,
  labelKey: TranslationKey,
  icon: LucideIcon,
  group: GroupId,
  order: number,
): ModuleEntry {
  const permission = MODULE_PERMISSIONS[id];
  return {
    id,
    path,
    labelKey,
    icon,
    group,
    order,
    permission,
    state: 'notImplemented',
    inMenu: true,
    mode: MODULE_MODES[id],
    collection: false,
    tabbed: false,
  };
}

/** The permission of each module (`docs/security/authorization.md#menu`). */
const MODULE_PERMISSIONS: Record<ModuleId, Permission> = {
  dashboard: 'dashboard.view',
  'sdr-manager': 'sdr.view',
  'spectrum-analyzer': 'spectrum.view',
  'antenna-alignment': 'antenna.view',
  'reception-history': 'receptions.view',
  'reception-quality': 'receptions.view',
  // Reading the received text is `receptions.view` on the server; the export is `images.export` (task 378).
  'text-search': 'receptions.view',
  'satellite-manager': 'satellites.view',
  'plugin-manager': 'plugins.view',
  'pipeline-manager': 'pipelines.view',
  'latest-images': 'images.view',
  'image-gallery': 'images.view',
  'image-viewer': 'images.view',
  'image-comparison': 'images.view',
  'image-animation': 'images.view',
  'product-catalog': 'images.view',
  'image-enhancement': 'images.process',
  // Reading the rules is `images.view` on the server; changing them `images.process` (`docs/security/authorization.md`).
  'enhanced-product-rules': 'images.view',
  'system-monitor': 'monitor.view',
  logs: 'logs.view',
  alerts: 'alerts.view',
  configuration: 'config.view',
  administration: 'administration.view',
  // Reading the policies and their runs is `config.view` on the server (`docs/security/authorization.md`).
  'retention-policies': 'config.view',
};

export const MODULES: readonly ModuleEntry[] = [
  // The dashboard is delivered (task 023): its general information is real; its other blocks say so.
  { ...entry('dashboard', '/', 'modules.dashboard', LayoutDashboard, 'top', 1), state: 'available' },
  // Delivered (task 160): the detected devices, their capabilities, status and the controls the driver supports.
  {
    ...entry('sdr-manager', '/sdr-manager', 'modules.sdrManager', Radio, 'reception', 1),
    state: 'available',
    // The Receivers collection screen since task 327: `/sdr-manager/<receiver>/<section>`.
    collection: true,
  },
  // Delivered (tasks 049 and 050): the live spectrum of a connected receiver and, on the same screen, its waterfall (one
  // subscription feeds both; task 271 left one menu entry, `/waterfall` redirects here); with no receiver it says so.
  {
    ...entry('spectrum-analyzer', '/spectrum-analyzer', 'modules.spectrumAnalyzer', AudioWaveform, 'reception', 2),
    state: 'available',
  },
  // Delivered (task 107): the Station page; the other pages of the module say they are not delivered.
  // Tabs with addresses since task 341; the Satellite tab is a collection: `/antenna-alignment/satellite/<satellite>/<section>`.
  { ...entry('antenna-alignment', '/antenna-alignment', 'modules.antennaAlignment', Compass, 'reception', 3), state: 'available', tabbed: true },
  // Delivered (task 170): the receptions the station recorded, with their statistics and products.
  { ...entry('reception-history', '/reception-history', 'modules.receptionHistory', History, 'reception', 4), state: 'available' },
  // Delivered (task 227): charts of the reception quality from the history and the live monitor.
  { ...entry('reception-quality', '/reception-quality', 'modules.receptionQuality', ChartLine, 'reception', 5), state: 'available' },
  // Delivered (task 379): composite searches over the received text (EMWIN bulletins, GOES DCS messages).
  { ...entry('text-search', '/text-search', 'modules.textSearch', FileSearch, 'reception', 6), state: 'available' },
  // Delivered (task 165): it lists only the profiles the server loaded, and says so when there are none.
  {
    ...entry('satellite-manager', '/satellite-manager', 'modules.satelliteManager', Satellite, 'processing', 1),
    state: 'available',
    // A collection screen since task 329 (route since task 338): `/satellite-manager/<profile>/<section>`.
    collection: true,
  },
  // Delivered (task 164): it lists exactly the plugins the server registered, and says so when there are none.
  {
    ...entry('plugin-manager', '/plugin-manager', 'modules.pluginManager', Puzzle, 'processing', 2),
    state: 'available',
    // A collection screen since task 325: `/plugin-manager/<plugin>/<section>`.
    collection: true,
  },
  // Delivered (task 074): it lists exactly the instances the configuration declares, and says so when there are none.
  {
    ...entry('pipeline-manager', '/pipeline-manager', 'modules.pipelineManager', Workflow, 'processing', 3),
    state: 'available',
    // A collection screen since task 330: `/pipeline-manager/<instance>/<section>`.
    collection: true,
  },
  // Delivered (task 220): the newest image of every product of a satellite, before the gallery.
  { ...entry('latest-images', '/latest-images', 'modules.latestImages', LayoutGrid, 'images', 1), state: 'available' },
  // Delivered (task 089): the images the index lists, with their thumbnails; with none it says so.
  { ...entry('image-gallery', '/image-gallery', 'modules.imageGallery', Images, 'images', 2), state: 'available' },
  // Delivered (task 090): reached from the gallery, so it has no menu item of its own.
  { ...entry('image-viewer', '/image-viewer', 'modules.imageViewer', Image, 'images', 3), state: 'available', inMenu: false },
  // Delivered (task 172): two images compared, reached from the gallery or the viewer, so it has no menu item of its own.
  { ...entry('image-comparison', '/image-comparison', 'modules.imageComparison', Columns2, 'images', 4), state: 'available', inMenu: false },
  // Delivered (task 221): the images of one product played as a loop, by default the current day.
  { ...entry('image-animation', '/image-animation', 'modules.imageAnimation', Film, 'images', 5), state: 'available' },
  // Delivered (task 218): what each channel and product kind is, with the counts of the index.
  { ...entry('product-catalog', '/product-catalog', 'modules.productCatalog', BookOpen, 'images', 6), state: 'available' },
  // Delivered (task 096): a chain of operations on one image, with a preview, stored as a derived version; the original is never changed.
  // It works on one image, reached from the viewer, so it has no menu item of its own (task 271); the address without a
  // product redirects to the gallery.
  { ...entry('image-enhancement', '/image-enhancement', 'modules.imageEnhancement', Sparkles, 'images', 7), state: 'available', inMenu: false },
  // Delivered (task 340): the rules of the automatic enhanced products, until then a panel of Configuration → Images, as
  // a collection screen: `/enhanced-product-rules/<rule>/<section>` (ADR-038 Amendment 1).
  {
    ...entry('enhanced-product-rules', '/enhanced-product-rules', 'modules.enhancedProductRules', Palette, 'images', 8),
    state: 'available',
    collection: true,
  },
  // Delivered (task 157): every measurement of the monitor with its recent history.
  { ...entry('system-monitor', '/system-monitor', 'modules.systemMonitor', Activity, 'system', 1), state: 'available' },
  // Delivered (task 156): the log followed live and read back from its files, with filters, search, export and the diagnostic bundle.
  { ...entry('logs', '/logs', 'modules.logs', ScrollText, 'system', 2), state: 'available' },
  // Delivered (task 034): the sections with no editable option say so inside the page.
  { ...entry('configuration', '/configuration', 'modules.configuration', Settings, 'system', 3), state: 'available' },
  // Delivered (task 173): the first administrator, users, roles and sessions; in the menu of administrators only.
  {
    ...entry('administration', '/administration', 'modules.administration', ShieldCheck, 'system', 4),
    state: 'available',
    // The users as a collection screen since task 333: `/administration/<user>/<section>`.
    collection: true,
  },
  // Delivered (task 339): the retention policies, until then the Advanced editor of Configuration → Storage, as a
  // collection screen: `/retention-policies/<policy>/<section>` (ADR-038).
  {
    ...entry('retention-policies', '/retention-policies', 'modules.retentionPolicies', Archive, 'system', 5),
    state: 'available',
    collection: true,
  },
  // Delivered (task 316): the alerts the station raised, with filters, detail and acknowledgment.
  { ...entry('alerts', '/alerts', 'modules.alerts', Bell, 'system', 6), state: 'available' },
];

/**
 * Entries the user may see in the menu: those with a menu item, of a mode the current interface
 * mode shows, and with no permission requirement or with the permission granted. Pure, so it is
 * tested without authentication.
 */
export function visibleModules(
  modules: readonly ModuleEntry[],
  granted: ReadonlySet<string>,
  mode: InterfaceMode,
): readonly ModuleEntry[] {
  return modules.filter(
    (m) => m.inMenu && shownIn(mode, m.mode) && (m.permission === null || granted.has(m.permission)),
  );
}

/** Visible entries of a group, in order. A group with none is not shown. */
export function entriesOfGroup(visible: readonly ModuleEntry[], group: GroupId): readonly ModuleEntry[] {
  return visible.filter((m) => m.group === group).sort((a, b) => a.order - b.order);
}
