// SPDX-License-Identifier: GPL-3.0-or-later

import type { Catalog } from '../../i18n/catalog';
import { shownIn, type InterfaceMode } from './interfaceMode';

/**
 * The mode registry (ADR-026): the only place that knows what belongs to the Advanced mode. Every
 * module, Configuration section, panel and field of a simple section is listed here; the menu, the
 * Configuration section list, the panels and the fields read it. Adding a module, a section or an
 * option of a simple section without a mode is a type error (the tables are keyed by the module
 * ids and by the catalog groups of the sections and options), and `registry.test.ts` checks the
 * sections and options the server describes. The rule for what is simple is in
 * docs/frontend/simple-forms.md.
 */

/** Modules (`app/modules.ts`), by registry id. */
export const MODULE_MODES = {
  dashboard: 'simple',
  'sdr-manager': 'advanced',
  'spectrum-analyzer': 'advanced',
  waterfall: 'advanced',
  'antenna-alignment': 'simple',
  'reception-history': 'advanced',
  'reception-quality': 'advanced',
  'satellite-manager': 'advanced',
  'plugin-manager': 'advanced',
  'pipeline-manager': 'advanced',
  'latest-images': 'simple',
  'image-gallery': 'simple',
  'image-viewer': 'simple',
  'image-comparison': 'simple',
  'image-animation': 'simple',
  'product-catalog': 'simple',
  'image-enhancement': 'advanced',
  'system-monitor': 'advanced',
  logs: 'advanced',
  configuration: 'simple',
  // Securing the station and its users is not an advanced task: it is in the Simple mode too.
  administration: 'simple',
} as const satisfies Record<string, InterfaceMode>;

export type ModuleId = keyof typeof MODULE_MODES;

/** Configuration sections: those of the server schema and `reception`, the simple setup. */
export type ConfigSectionId = keyof Catalog['configuration']['section'];

export const SECTION_MODES: Readonly<Record<ConfigSectionId, InterfaceMode>> = {
  // The interface mode switch lives here; every option of the section is advanced.
  general: 'simple',
  network: 'advanced',
  interface: 'simple',
  security: 'advanced',
  // The simple setup of task 234 replaces `sdr` and `pipelines` in the Simple mode.
  reception: 'simple',
  sdr: 'advanced',
  satellites: 'advanced',
  antenna: 'advanced',
  pipelines: 'advanced',
  processing: 'advanced',
  storage: 'simple',
  database: 'advanced',
  images: 'simple',
  monitoring: 'advanced',
  plugins: 'advanced',
};

type OptionsOf<S extends keyof Catalog['configLabel']> = keyof Catalog['configLabel'][S] & string;

/**
 * The options of each simple section. An option of an advanced section is advanced with it; an
 * option the server sends that is not listed here is treated as advanced (the test catches it).
 */
export const FIELD_MODES: {
  readonly general: Readonly<Record<OptionsOf<'general'>, InterfaceMode>>;
  readonly interface: Readonly<Record<OptionsOf<'interface'>, InterfaceMode>>;
  readonly storage: Readonly<Record<OptionsOf<'storage'>, InterfaceMode>>;
  readonly images: Readonly<Record<OptionsOf<'images'>, InterfaceMode>>;
} = {
  general: { dataDir: 'advanced', logLevel: 'advanced' },
  interface: { language: 'simple' },
  storage: {
    productsDir: 'simple',
    minFreeMib: 'simple',
    // The policy editor with every selector; its simple form is task 257.
    retentionPolicies: 'advanced',
    retentionIntervalMinutes: 'advanced',
    // What is stored (task 255): one switch in the Simple mode, the list of kinds in the Advanced.
    keepOnlyImages: 'simple',
    keepOriginalImageFiles: 'advanced',
    keepEmwinText: 'advanced',
    keepEmwinGraphics: 'advanced',
    keepTextMessages: 'advanced',
    keepDcsFiles: 'advanced',
    keepOtherFiles: 'advanced',
  },
  images: {
    thumbnailSize: 'advanced',
    previewMaxSide: 'advanced',
    tileSize: 'advanced',
    jpegQuality: 'advanced',
    tilesKeepDays: 'advanced',
    animationMaxFrames: 'advanced',
    animationFfmpegPath: 'advanced',
    animationMaxExportMib: 'advanced',
    // The master switch of the automatic enhanced products (task 249) and their rules, edited by their panel.
    enhancedProducts: 'simple',
    enhancementRules: 'advanced',
    // The switches of task 252, compatibility aliases the form keeps and never shows since task 249.
    colourFalseColour: 'advanced',
    colourInfrared: 'advanced',
    colourRegionFd: 'advanced',
    colourRegionM1: 'advanced',
    colourRegionM2: 'advanced',
    colourWaitMinutes: 'advanced',
    // Discarding the images that did not arrive whole (task 256): the switch in the Simple mode,
    // the least share of segments in the Advanced.
    discardIncomplete: 'simple',
    minimumCompletePercent: 'advanced',
  },
};

/** Panels shown inside a Configuration section, beside or instead of its generated form. */
export const PANEL_MODES = {
  /** The interface mode switch itself (Configuration → General). */
  interfaceMode: 'simple',
  /** The retention policy editor of task 171 (Configuration → Storage). */
  retention: 'advanced',
  /** The ready retention choices of task 257 (Configuration → Storage): clean what is not an image, what is incomplete,
   * what is old or beyond a size, each an ordinary policy confirmed through its preview. */
  retentionSimple: 'simple',
  /** The automatic enhanced products of task 249 (Configuration → Images): the state and the rules on or off; their
   * editor, the back-fill and the reset show in the Advanced mode only. */
  enhancedProducts: 'simple',
  /** The map layers of the Image Viewer (task 246): three switches, off by default. */
  mapLayers: 'simple',
  /** The graticule spacing of the map layers. */
  mapGridStep: 'advanced',
  /** The processing history of the Image Viewer (task 106): the chains, their re-application and the deletion of versions. */
  processingHistory: 'advanced',
} as const satisfies Record<string, InterfaceMode>;

export type PanelId = keyof typeof PANEL_MODES;

function isSection(id: string): id is ConfigSectionId {
  return Object.hasOwn(SECTION_MODES, id);
}

/** The mode of a section; a section the registry does not know is advanced. */
export function sectionMode(section: string): InterfaceMode {
  return isSection(section) ? SECTION_MODES[section] : 'advanced';
}

/**
 * The mode of an option by its key (`storage.productsDir`): the option's own mode in a simple
 * section, the section's mode otherwise; an unknown option is advanced.
 */
export function fieldMode(key: string): InterfaceMode {
  const dot = key.indexOf('.');
  const section = dot < 0 ? key : key.slice(0, dot);
  if (sectionMode(section) === 'advanced') return 'advanced';
  const options = (FIELD_MODES as Readonly<Record<string, Readonly<Record<string, InterfaceMode>> | undefined>>)[section];
  const own = options === undefined ? undefined : options[key.slice(dot + 1)];
  return own ?? 'advanced';
}

export function sectionShown(current: InterfaceMode, section: string): boolean {
  return shownIn(current, sectionMode(section));
}

export function fieldShown(current: InterfaceMode, key: string): boolean {
  return shownIn(current, fieldMode(key));
}

export function panelShown(current: InterfaceMode, panel: PanelId): boolean {
  return shownIn(current, PANEL_MODES[panel]);
}
