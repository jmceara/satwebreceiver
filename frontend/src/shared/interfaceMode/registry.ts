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
  'antenna-alignment': 'simple',
  'reception-history': 'advanced',
  'reception-quality': 'advanced',
  // The composite search of the received text (task 379) is a tool for the Advanced mode, like the reception history.
  'text-search': 'advanced',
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
  // The alerts the station raised (task 316): the operator reads and acknowledges them in both modes.
  alerts: 'simple',
  configuration: 'simple',
  // Securing the station and its users is not an advanced task: it is in the Simple mode too.
  administration: 'simple',
  // The retention policies (task 339): the Advanced editor of Configuration → Storage as a collection screen.
  'retention-policies': 'advanced',
  // The rules of the automatic enhanced products (task 340): both modes switch a rule on or off; the editor fields
  // (`images.enhancementRules.<rule>.<option>`, not listed below) and the other actions are advanced.
  'enhanced-product-rules': 'simple',
} as const satisfies Record<string, InterfaceMode>;

export type ModuleId = keyof typeof MODULE_MODES;

/** The sections of the server schema (those the Configuration page names, and the two edited in screens of their own, see
 * `UNLISTED_SECTIONS`) and `reception`, the simple setup. */
export type ConfigSectionId = keyof Catalog['configuration']['section'] | 'pipelines' | 'alerts';

/**
 * Sections of the server schema the Configuration page does not list: their options are edited in a screen of their
 * own, so a section here would hold only a sentence and a link. `pipelines` (the receptions: Pipeline Manager) and
 * `alerts` (the rules, noise and channels: Alerts). They keep their mode and option entries, which describe the schema.
 */
export const UNLISTED_SECTIONS: readonly string[] = ['pipelines', 'alerts'];

type OptionsOf<S extends keyof Catalog['configLabel']> = keyof Catalog['configLabel'][S] & string;

/**
 * The options of each section the server describes. An option the server sends that is not listed
 * here is treated as advanced (the registry test catches it). A section with no simple option and no
 * simple panel is not listed in the Simple mode (`SECTION_MODES`).
 */
export const FIELD_MODES: {
  readonly general: Readonly<Record<OptionsOf<'general'>, InterfaceMode>>;
  readonly network: Readonly<Record<OptionsOf<'network'>, InterfaceMode>>;
  readonly interface: Readonly<Record<OptionsOf<'interface'>, InterfaceMode>>;
  readonly security: Readonly<Record<OptionsOf<'security'>, InterfaceMode>>;
  readonly sdr: Readonly<Record<OptionsOf<'sdr'>, InterfaceMode>>;
  readonly satellites: Readonly<Record<OptionsOf<'satellites'>, InterfaceMode>>;
  readonly antenna: Readonly<Record<string, InterfaceMode>>;
  readonly pipelines: Readonly<Record<OptionsOf<'pipelines'>, InterfaceMode>>;
  readonly processing: Readonly<Record<OptionsOf<'processing'>, InterfaceMode>>;
  readonly storage: Readonly<Record<OptionsOf<'storage'>, InterfaceMode>>;
  readonly database: Readonly<Record<OptionsOf<'database'>, InterfaceMode>>;
  readonly images: Readonly<Record<OptionsOf<'images'>, InterfaceMode>>;
  readonly monitoring: Readonly<Record<string, InterfaceMode>>;
  readonly alerts: Readonly<Record<string, InterfaceMode>>;
  readonly plugins: Readonly<Record<OptionsOf<'plugins'>, InterfaceMode>>;
} = {
  // The recovery after an unexpected shutdown (task 158) is tuning: the defaults suit a station.
  general: {
    dataDir: 'advanced',
    logLevel: 'advanced',
    resumeAfterUnexpectedShutdown: 'advanced',
    crashLoopLimit: 'advanced',
    crashLoopWindowMinutes: 'advanced',
  },
  // A station behind a reverse proxy needs its host names and trusted proxies (tasks 124 and 269);
  // the certificate files and the redirect port are TLS tuning.
  network: {
    listenAddress: 'simple',
    port: 'simple',
    allowedHosts: 'simple',
    trustedProxies: 'simple',
    https: 'advanced',
    certificateFile: 'advanced',
    privateKeyFile: 'advanced',
    httpRedirectPort: 'advanced',
    phoneHttpsPort: 'advanced',
  },
  interface: {
    language: 'simple',
    dashboardStyle: 'simple',
    dashboardPreset: 'advanced',
    theme: 'simple',
    density: 'advanced',
    menuVariant: 'simple',
  },
  security: {
    sessionIdleMinutes: 'simple',
    sessionLifetimeDays: 'simple',
    wsMaxConnections: 'advanced',
    wsMaxConnectionsPerUser: 'advanced',
    wsMaxConnectionsPerAddress: 'advanced',
    rateLimitEnabled: 'advanced',
    rateLimitReadPerMinute: 'advanced',
    rateLimitWritePerMinute: 'advanced',
    rateLimitHeavyPerMinute: 'advanced',
    rateLimitBurstSeconds: 'advanced',
    httpHeaderReadTimeoutSeconds: 'advanced',
    httpMaxConnections: 'advanced',
  },
  // The simple setup (`reception`) replaces the device and the pipeline editors in the Simple mode.
  sdr: {
    scanIntervalSeconds: 'advanced',
    simulatedDevicesEnabled: 'advanced',
    maxConnectedDevices: 'advanced',
    devices: 'advanced',
    playbackFiles: 'advanced',
    // The remote SDR sources (task 283) are shown in the Simple mode: the simple Reception setup has no other
    // place to declare an rtl_tcp or SpyServer receiver, and a source on the network needs no tuning to be added.
    remoteSources: 'simple',
  },
  // Which satellites to receive is needed to run the station; the frequency corrections are tuning.
  satellites: { selection: 'simple', frequencyOverrides: 'advanced' },
  // Where the station is matters for the pass predictions; the antenna, the pointing and the orbital data are tuning.
  antenna: { station: 'simple', antenna: 'advanced', pointing: 'advanced', orbitalData: 'advanced' },
  pipelines: { instances: 'advanced' },
  processing: { profileOverrides: 'advanced' },
  database: {
    backend: 'advanced',
    sqliteFile: 'advanced',
    host: 'advanced',
    port: 'advanced',
    name: 'advanced',
    user: 'advanced',
    tlsMode: 'advanced',
    caFile: 'advanced',
    connectTimeoutSeconds: 'advanced',
  },
  // The time series of the metrics (task 406): when they reach the SD card and how long they are kept.
  monitoring: { qualityHistory: 'advanced', metricsHistory: 'advanced' },
  alerts: { rules: 'advanced', noise: 'advanced', channels: 'advanced' },
  plugins: { goesHritStoreLritFiles: 'advanced' },
  storage: {
    productsDir: 'simple',
    minFreeMib: 'simple',
    // The policy editor with every selector; its simple form is task 257.
    retentionPolicies: 'advanced',
    retentionIntervalMinutes: 'advanced',
    // The automatic backup (task 030): its interval in both modes, the number kept in the Advanced.
    backupIntervalHours: 'simple',
    backupKeep: 'advanced',
    // What is stored (task 255): one switch in the Simple mode, the list of kinds in the Advanced.
    keepOnlyImages: 'simple',
    keepOriginalImageFiles: 'advanced',
    keepEmwinText: 'advanced',
    keepEmwinGraphics: 'advanced',
    keepTextMessages: 'advanced',
    keepDcsFiles: 'advanced',
    keepOtherFiles: 'advanced',
    // Weather bulletin retention (task 212).
    bulletinBudgetMib: 'advanced',
    bulletinAlertGraceDays: 'advanced',
    bulletinFollowDays: 'advanced',
    bulletinMaxEventDays: 'advanced',
    bulletinFollow: 'advanced',
    bulletinDropClasses: 'advanced',
    // The search database of the received text (task 376).
    textIndexEnabled: 'advanced',
    textIndexFlushSeconds: 'advanced',
    textIndexFlushBatch: 'advanced',
    textIndexBufferRecords: 'advanced',
    textIndexBufferMib: 'advanced',
    textIndexBulletinDays: 'advanced',
    textIndexDcsDays: 'advanced',
    textIndexMaxMib: 'advanced',
    textIndexDcsAllPlatforms: 'advanced',
    textIndexDcsFilterFile: 'advanced',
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
    // The master switch of the automatic enhanced products (task 249); the rules, edited by their screen (task 340).
    enhancedProducts: 'simple',
    simpleTypeColour: 'advanced',
    simpleTypeClouds: 'advanced',
    simpleTypeMoisture: 'advanced',
    simpleTypeStorms: 'advanced',
    simpleTypeSeaTemperature: 'advanced',
    simpleTypeGroundTemperature: 'advanced',
    simpleTypeCloudHeight: 'advanced',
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
    // The public gallery (task 274), edited by its panel in both modes.
    publicGallery: 'simple',
    // The watermark (task 394), edited by its panel (task 396) in both modes, like the public gallery it marks.
    watermark: 'simple',
  },
};

/** Panels shown inside a Configuration section, beside or instead of its generated form. */
export const PANEL_MODES = {
  /** The interface mode switch itself (Configuration → General). */
  interfaceMode: 'simple',
  /** The layout style of the list screens (task 323, Configuration → General), in both modes. */
  layoutStyle: 'simple',
  /** Where the retention policy editor of task 171 was (Configuration → Storage): since task 339 a link to the
   * Retention Policies screen. */
  retention: 'advanced',
  /** The ready retention choices of task 257 (Configuration → Storage): clean what is not an image, what is incomplete,
   * what is old or beyond a size, each an ordinary policy confirmed through its preview. */
  retentionSimple: 'simple',
  /** When the metrics history is written to the disk and how long it is kept (task 406, Configuration → Monitoring). */
  metricsHistory: 'advanced',
  /** The automatic enhanced products of task 249 (Configuration → Images): the state, the counters and the back-fill
   * progress; since task 340 the rules are the Enhanced Product Rules screen, which the panel links to. */
  enhancedProducts: 'simple',
  /** The public gallery of task 274 (Configuration → Images): on or off, the products shown, the title, the age window
   * and the station position, in both modes. */
  publicGallery: 'simple',
  /** The watermark of task 396 (Configuration → Images): scope, text, logo, and the editor that places it over a sample, in
   * both modes. */
  watermark: 'simple',
  /** The map layers of the Image Viewer (task 246): three switches, off by default. */
  mapLayers: 'simple',
  /** The graticule spacing of the map layers. */
  mapGridStep: 'advanced',
  /** The processing history of the Image Viewer (task 106): the chains, their re-application and the deletion of versions. */
  processingHistory: 'advanced',
} as const satisfies Record<string, InterfaceMode>;

export type PanelId = keyof typeof PANEL_MODES;

/** The Configuration section each panel is in; the panels of other screens are not listed. */
export const PANEL_SECTIONS: Readonly<Partial<Record<PanelId, ConfigSectionId>>> = {
  interfaceMode: 'general',
  layoutStyle: 'general',
  retention: 'storage',
  retentionSimple: 'storage',
  metricsHistory: 'monitoring',
  enhancedProducts: 'images',
  publicGallery: 'images',
  watermark: 'images',
};

/** Simple when the section has a simple option or a simple panel; the simple setup (`reception`) is one as a whole. */
function derivedMode(section: ConfigSectionId): InterfaceMode {
  if (section === 'reception') return 'simple';
  const options: Readonly<Record<string, InterfaceMode>> = FIELD_MODES[section];
  const panels = (Object.keys(PANEL_SECTIONS) as PanelId[]).filter((panel) => PANEL_SECTIONS[panel] === section);
  const simple = Object.values(options).includes('simple') || panels.some((panel) => PANEL_MODES[panel] === 'simple');
  return simple ? 'simple' : 'advanced';
}

const sectionEntry = (section: ConfigSectionId) => [section, derivedMode(section)] as const;

/** Every section, so that one added to the catalog without an entry here does not compile. */
const SECTION_IDS: Readonly<Record<ConfigSectionId, true>> = {
  general: true,
  network: true,
  interface: true,
  security: true,
  reception: true,
  sdr: true,
  satellites: true,
  antenna: true,
  pipelines: true,
  processing: true,
  storage: true,
  database: true,
  images: true,
  monitoring: true,
  alerts: true,
  plugins: true,
};

/**
 * The mode of each section, derived from its options and panels (owner correction 2026-12-24): the Simple mode
 * does not list a section where it would only say how many options the Advanced mode has. Its address still
 * opens it, under the *Advanced screen* banner, and the open section is always listed.
 */
export const SECTION_MODES = Object.fromEntries(
  (Object.keys(SECTION_IDS) as ConfigSectionId[]).map(sectionEntry),
) as Readonly<Record<ConfigSectionId, InterfaceMode>>;

/**
 * The settings of one receiver in the Receivers screen (task 327, ADR-038 decision 6): the fields of
 * an entry of `sdr.devices` and of `sdr.remoteSources`, by setting id. Starting, reconnecting, the
 * frequency, the gain and the Bias-T are simple; the sample rate, the bandwidth, the stream format,
 * the per-stage gains, the reconnection intervals and the settings particular to a model are tuning.
 * The connection of a remote source is simple, as `sdr.remoteSources` is.
 */
export const RECEIVER_SETTING_MODES = {
  connectAtStartup: 'simple',
  recordAtStartup: 'simple',
  reconnectEnabled: 'simple',
  reconnectInitial: 'advanced',
  reconnectMax: 'advanced',
  remember: 'simple',
  frequency: 'simple',
  sampleRate: 'advanced',
  bandwidth: 'advanced',
  format: 'advanced',
  gainMode: 'simple',
  gainOverall: 'simple',
  gainStage: 'advanced',
  gainPreset: 'simple',
  gainPresetIndex: 'simple',
  agc: 'simple',
  biasTee: 'simple',
  deviceSetting: 'advanced',
  remoteName: 'simple',
  remoteId: 'simple',
  remoteProtocol: 'simple',
  remoteHost: 'simple',
  remotePort: 'simple',
  remoteFormat: 'simple',
  remoteBiasTeeFork: 'simple',
  remoteConnectTimeout: 'simple',
  remoteInactivityTimeout: 'simple',
  remoteReconnect: 'simple',
  remoteInitialInterval: 'simple',
  remoteMaxInterval: 'simple',
} as const satisfies Record<string, InterfaceMode>;

export type ReceiverSettingId = keyof typeof RECEIVER_SETTING_MODES;

/**
 * The settings of one pipeline instance in the Pipeline Manager (task 330, ADR-038 decision 6): the
 * fields of an entry of `pipelines.instances`, by setting id. The group *Reception* (plugin, pipeline,
 * receiver, satellite, how it starts: `autostart` and `passGate` as one choice, and the margins of a
 * reception started with the passes) is simple; recording the IQ of each pass is advanced. The stage parameters are advanced, except those
 * listed in `PIPELINE_PRODUCT_PARAMETERS`.
 */
export const PIPELINE_SETTING_MODES = {
  plugin: 'simple',
  pipeline: 'simple',
  source: 'simple',
  satellite: 'simple',
  start: 'simple',
  passGateStart: 'simple',
  passGateStop: 'simple',
  recordIq: 'advanced',
} as const satisfies Record<string, InterfaceMode>;

export type PipelineSettingId = keyof typeof PIPELINE_SETTING_MODES;

/**
 * Stage parameters, by parameter key, that decide what a reception keeps as products: they are drawn
 * in the group *Products* of an instance with this mode instead of in the group of their stage.
 * *Fill missing lines* (`fill_missing`, the GOES HRIT file reconstruction) is simple.
 */
export const PIPELINE_PRODUCT_PARAMETERS: Readonly<Record<string, InterfaceMode>> = {
  fill_missing: 'simple',
};

function isSection(id: string): id is ConfigSectionId {
  return Object.hasOwn(SECTION_MODES, id);
}

/** The mode of a section; a section the registry does not know is advanced. */
export function sectionMode(section: string): InterfaceMode {
  return isSection(section) ? SECTION_MODES[section] : 'advanced';
}

/**
 * The mode of an option by its key (`storage.productsDir`): the option's own mode; an option the
 * registry does not know is advanced.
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
