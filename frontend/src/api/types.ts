// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * Types of the Web API (`docs/architecture/api-conventions.md`, `docs/modules/swr-api.md`).
 * Field names are the ones of the JSON bodies; a value the backend could not determine is `null`.
 */

/** Exact names of the standard states. */
export type StandardStateName =
  | 'Available'
  | 'Running'
  | 'Stopped'
  | 'Initializing'
  | 'Warning'
  | 'Error'
  | 'Not Implemented'
  | 'Unsupported';

export const STANDARD_STATE_NAMES: readonly StandardStateName[] = [
  'Available',
  'Running',
  'Stopped',
  'Initializing',
  'Warning',
  'Error',
  'Not Implemented',
  'Unsupported',
];

/** Reason attached to a `Warning` or `Error` state. */
export interface StateReason {
  /** Stable machine-readable code, the key of the translated text. */
  code: string;
  /** English text, shown when no translation exists for `code`. */
  message: string;
}

/** A standard state with its reason and the moment it was entered (RFC 3339, UTC). */
export interface StateInfo {
  state: StandardStateName;
  reason: StateReason | null;
  since: string;
}

/** Body of `GET /api/v1/system/info`. */
export interface SystemInfo {
  name: string;
  /** `MAJOR.MINOR.PATCH`, the same value as the version of the interface. */
  version: string;
  build: {
    number: number;
    revision: string;
    kind: 'ci' | 'local';
  };
  state: StateInfo;
  /** RFC 3339, UTC, millisecond precision. */
  startTime: string;
  uptimeSeconds: number;
  os: {
    name: string | null;
    version: string | null;
  };
  architecture: string;
  hardwareModel: string | null;
  /** IANA name of the time zone of the server; absent or `null` when unknown. */
  timeZone?: string | null;
}

/** Validation problem of one input field. */
export interface FieldProblem {
  field: string;
  code: string;
  message: string;
}

/** Body of every error response. */
export interface ApiErrorBody {
  error: {
    code: string;
    class: string;
    message: string;
    requestId: string;
    fields?: FieldProblem[];
  };
}

/** Data of the `system.status` channel: the state of the system and the uptime. */
export interface SystemStatusData {
  state: StateInfo;
  uptimeSeconds: number;
}

/** Name of the first WebSocket channel. */
export const SYSTEM_STATUS_CHANNEL = 'system.status';

/** Name of the monitoring channel: the snapshot of every measurement. */
export const MONITOR_CHANNEL = 'monitor.snapshot';

/** Where the value of a measurement comes from. Everything but `measured` is labelled. */
export type Provenance = 'measured' | 'calculated' | 'estimate' | 'unavailable';

export const PROVENANCES: readonly Provenance[] = ['measured', 'calculated', 'estimate', 'unavailable'];

/** One measurement of the monitoring. `value` is `null` exactly when `provenance` is `unavailable`. */
export interface Measurement {
  /** `<group>.<subject>`, a stable name. */
  name: string;
  /** `s`, `bytes`, `percent`, `celsius`, `count` or `text`. */
  unit: string;
  value: number | string | null;
  provenance: Provenance;
  /** RFC 3339, UTC; `null` before the first sample. */
  sampledAt: string | null;
  /** Values from which a warning and an error are shown, from the performance profile; `null` when none. */
  thresholds: { warning: number; error: number } | null;
}

/** Body of `GET /api/v1/monitor/snapshot` and data of the `monitor.snapshot` channel. */
export interface MonitorSnapshot {
  /** Increases with every sample taken. */
  sequence: number;
  time: string;
  /** Degradation level in effect: `normal`, `elevated`, `high` or `critical`. */
  degradationLevel: string;
  measurements: Measurement[];
}

/** Body of `GET /api/v1/monitor/history/{name}`. */
export interface MonitorHistory {
  name: string;
  unit: string;
  /** Most points kept; 0 for a measurement without history. */
  capacity: number;
  /** Oldest first; `value` is `null` for a moment the measurement was unavailable. */
  points: { time: string; value: number | null }[];
}

/**
 * A message of a channel (`event` of the WebSocket protocol,
 * `docs/architecture/api-conventions.md#messages`).
 */
export interface ChannelEvent<T = unknown> {
  channel: string;
  /** Increases by one per message of the channel on the connection. */
  seq: number;
  /** RFC 3339, UTC, millisecond precision: the moment the backend published it. */
  time: string;
  /** Updates of the channel this client lost since the previous message (slow client). */
  dropped: number;
  data: T;
}

/** The error object of an `error` message: the same as the REST error body. */
export interface SocketServerError {
  code: string;
  class: string;
  message: string;
  requestId: string;
  fields?: FieldProblem[];
}

/** What the server sends on the WebSocket. */
export type ServerMessage =
  | { type: 'subscribed'; id: string; channel: string; binaryId?: number }
  | { type: 'unsubscribed'; id: string; channel: string }
  | ({ type: 'event' } & ChannelEvent)
  | { type: 'error'; id: string | null; error: SocketServerError };

/** Kind of a configuration field (`FieldKind` of `swr-config`). */
export type ConfigFieldKind =
  | {
      type:
        | 'boolean'
        | 'integer'
        | 'path'
        | 'text'
        | 'ipAddress'
        | 'networkList'
        | 'hostNameList'
        | 'profileOverrides'
        | 'satelliteSelection'
        | 'satelliteFrequencyOverrides'
        | 'sdrDevices'
        | 'sdrPlaybackFiles'
        | 'sdrRemoteSources'
        | 'pipelineInstances'
        | 'retentionPolicies'
        | 'enhancementRules'
        | 'qualityHistory'
        | 'metricsHistory'
        | 'alertRules'
        | 'alertNoise'
        | 'alertChannels'
        | 'publicGallery'
        | 'watermark'
        | 'station'
        | 'antennaUnit'
        | 'pointing'
        | 'orbitalData';
    }
  | { type: 'enumeration'; values: string[] };

/** What one key or value of a list or map option is (`ItemKind` of `swr-config`, task 203). */
export type ConfigItemKind =
  | 'text'
  | 'identifier'
  | 'cidr'
  | 'hostName'
  | 'frequency'
  | 'parameterValue'
  | 'transmissionReference'
  | 'entry'
  | 'choice'
  | 'integer';

/** Where the accepted choices of a key or value are read (`ChoiceSource` of `swr-config`). */
export type ConfigChoiceSource =
  | 'profileParameters'
  | 'satellitePipelines'
  | 'satelliteProfiles'
  | 'satelliteTransmissions';

/** Metadata of the keys or the values of a list or map option. */
export interface ConfigItem {
  kind: ConfigItemKind;
  choices: ConfigChoiceSource | null;
  minimum: number | null;
  maximum: number | null;
  maxLength: number | null;
  unit: string | null;
  /** The accepted texts of a `choice` (metadata version 3). */
  values?: string[];
  /** The options of an `entry` that can be described (metadata version 3). */
  options?: ConfigEntryOption[];
}

/** One option of an object entry: its name and what its value is (`EntryOption` of `swr-config`). */
export interface ConfigEntryOption {
  name: string;
  item: ConfigItem;
}

/** Metadata of the items of a list (`key` is `null`) or map option. */
export interface ConfigItems {
  key: ConfigItem | null;
  value: ConfigItem;
}

/** Metadata of one option, from `GET /api/v1/config/schema`. */
export interface ConfigField {
  /** `section.option`. */
  key: string;
  kind: ConfigFieldKind;
  default: unknown;
  minimum: number | null;
  maximum: number | null;
  maxLength: number | null;
  maxItems: number | null;
  unit: string | null;
  /** The keys and values of a list or map option (metadata version 2); absent from version 1. */
  items?: ConfigItems | null;
  restartRequired: boolean;
  affectsReception: boolean;
  environment: string | null;
  /** Key of the translated description. */
  descriptionKey: string;
  /** A secret is never sent to the interface; it only says whether it is set. */
  secret: boolean;
}

/** Body of `GET /api/v1/config/schema`. */
export interface ConfigSchema {
  schemaVersion: number;
  /** Version of the field metadata: 2 since task 203; absent means 1. */
  metadataVersion?: number;
  sections: string[];
  fields: ConfigField[];
}

/** Body of `GET /api/v1/config`. */
export interface ConfigDocument {
  revision: string;
  /** Keys of the options whose stored value differs from the one in effect. */
  restartPending: string[];
  settings: Record<string, unknown>;
}

/** One problem of a candidate document. */
export interface ConfigIssue {
  path: string;
  code: string;
  params: Record<string, unknown>;
  severity: 'error' | 'warning';
}

/** Body of `POST /api/v1/config/validate`. */
export interface ConfigValidation {
  valid: boolean;
  issues: ConfigIssue[];
}

/** Body of a successful `PUT /api/v1/config/sections/{section}`. */
export interface ConfigSaved {
  revision: string;
  changedSections: string[];
  restartPending: string[];
  warnings: ConfigIssue[];
}

/** One parameter of the performance profile, from `GET /api/v1/system/platform`. */
export interface PlatformParameter {
  key: string;
  kind: 'number' | 'flag';
  unit: string;
  /** The value in effect. */
  value: number | boolean;
  /** The value of the profile, before any override. */
  profileValue: number | boolean;
  /** Hard limits; `null` for flags. */
  minimum: number | null;
  maximum: number | null;
  powerOfTwo: boolean;
  overridden: boolean;
  estimate: boolean;
}

/**
 * Body of `GET /api/v1/system/platform`, the part the interface reads: the selected profile and its
 * parameters. The description and the degradation contract are documented in `swr-api.md`.
 */
export interface PlatformReport {
  profile: {
    id: string;
    name: string;
    parameters: PlatformParameter[];
  };
}

/** Body of `GET /api/v1/system/restart`. */
export interface RestartCapability {
  available: boolean;
}

/** Operational status of a satellite (`OperationalStatus` of `swr-satellite`). */
export type SatelliteStatus = 'transmitting' | 'standby' | 'not-transmitting' | 'decommissioned';

/** A value with the source it was checked against and the date of the check. */
export interface Verified<T> {
  value: T;
  source: string;
  /** `YYYY-MM-DD`. */
  verifiedOn: string;
}

export type SatelliteOrbit =
  | { type: 'geostationary'; longitudeDegrees: Verified<number> }
  | { type: 'other'; orbitalDataReference: Verified<string> };

export interface SatelliteTransmission {
  id: string;
  /** Identifier of the protocol plugin. */
  plugin: string;
  frequencyHz: Verified<number>;
  polarization: string;
  symbolRateReference: string | null;
}

/** A satellite profile as verified, with its sources and dates. */
export interface SatelliteProfile {
  schemaVersion: number;
  id: string;
  name: string;
  operator: string;
  profileVersion: number;
  /** An invented example, not data about a real satellite. */
  synthetic: boolean;
  orbit: SatelliteOrbit;
  status: Verified<SatelliteStatus>;
  transmissions: SatelliteTransmission[];
  /** NORAD catalog number (schema version 2), absent when it is not verified. */
  noradId?: Verified<number>;
  /** Notes for pointing the antenna (schema version 2). */
  pointingNotes?: string;
}

/** A transmission with the frequency in effect; an operator override is identified. */
export interface EffectiveTransmission {
  id: string;
  frequencyHz: number;
  profileFrequencyHz: number;
  overridden: boolean;
}

export interface SatelliteProfileView {
  profile: SatelliteProfile;
  effectiveTransmissions: EffectiveTransmission[];
  /** The first-use suggestion while nothing is selected. */
  suggested: boolean;
  selectedBy: string[];
}

export type SelectionSource = 'configured' | 'suggested' | 'none';

export interface SatelliteSelectionView {
  pipelineId: string;
  profileId: string | null;
  source: SelectionSource;
  status: SatelliteStatus | null;
  staleProfileId: string | null;
}

/** Body of `GET /api/v1/satellites`. */
export interface SatelliteList {
  /** Revision to send with a selection. */
  revision: string;
  profiles: SatelliteProfileView[];
  skipped: { origin: string; reasons: string[] }[];
  ignoredOverrides: { key: string; reason: string }[];
  selections: SatelliteSelectionView[];
  suggestion: string | null;
}

/** Body of `PUT /api/v1/satellites/selection/{pipeline}`. */
export interface SatelliteSelected {
  revision: string;
  selection: SatelliteSelectionView;
  status: SatelliteStatus;
  notTransmitting: boolean;
  warnings: ConfigIssue[];
}

/** The four states a plugin can have (`PluginState` of `swr-plugin`). */
export type PluginStateName = 'available' | 'running' | 'error' | 'unsupported';

/** Why a plugin is refused or cannot be used. `message` is a technical text in English. */
export interface PluginReason {
  code: string;
  /** The metadata field concerned. */
  field: string;
  message: string;
}

/** A plugin as the list shows it; the declared values are `null` when missing. */
export interface PluginSummary {
  position: number;
  id: string | null;
  name: string | null;
  protocol: string | null;
  version: string | null;
  state: PluginStateName;
  reasons: PluginReason[];
}

/** Body of `GET /api/v1/plugins`. */
export interface PluginList {
  /** Plugin contract of the server, `major.minor`. */
  contract: string;
  plugins: PluginSummary[];
}

/** Type and limits of a configuration parameter. */
export type PluginParameterKind =
  | { type: 'integer'; min: number; max: number; step: number }
  | { type: 'float'; min: number; max: number }
  | { type: 'boolean' }
  | { type: 'enumeration'; choices: string[] }
  | { type: 'text'; maxLen: number };

export interface PluginParameter {
  key: string;
  kind: PluginParameterKind;
  unit: string | null;
  default: boolean | number | string;
  descriptionKey: string;
  /** May change while running; otherwise a restart is needed. */
  live: boolean;
}

export interface PluginPort {
  name: string;
  kind: string;
}

export interface PluginStage {
  id: string;
  kind: string;
  inputs: PluginPort[];
  outputs: PluginPort[];
  /**
   * What an instance accepts for this stage; `null` when the application has no stage factory of
   * this kind, so the parameters are not known (task 207).
   */
  parameters: PluginParameter[] | null;
}

export interface PluginLink {
  /** `source`, `sink` or `<stage>.<port>`. */
  from: string;
  to: string;
  capacityClass: string | null;
  capacityFixed: number | null;
}

export interface PluginPipeline {
  id: string;
  name: string;
  version: string;
  contractVersion: number;
  stages: PluginStage[];
  links: PluginLink[];
}

/** The 13 mandatory fields of a plugin. */
export interface PluginMetadata {
  id: string;
  name: string;
  version: string;
  description: string;
  protocol: string;
  supportedSatellites: string[];
  capabilities: string[];
  hardwareRequirements: { minSampleRate: number; minBandwidthHz: number; platforms: string[] };
  configurationParameters: PluginParameter[];
  availablePipelines: PluginPipeline[];
  outputFormats: string[];
  dependencies: { plugin: string; minVersion: string }[];
  compatibility: {
    pluginContract: string;
    pipelineContract: number;
    stageContract: string;
    validatedPlatforms: string[];
  };
}

/** Body of `GET /api/v1/plugins/{id}`; `metadata` is `null` when the metadata was refused. */
export interface PluginDetail extends PluginSummary {
  metadata: PluginMetadata | null;
}

/** Name of the channel that carries the SDR device list (task 204). */
export const SDR_DEVICES_CHANNEL = 'sdr.devices';

/** Who may use a device now: listed and free, owned by the station, failed, or not detected. */
export type SdrAvailabilityState = 'free' | 'owned' | 'error' | 'disconnected';

/** A code and a technical message in English, as the driver or the device manager gave them. */
export interface SdrReason {
  code: string;
  message: string;
}

export interface SdrAvailability {
  state: SdrAvailabilityState;
  /** Life cycle of the device manager; `null` for a device that is not detected. */
  lifecycle: string | null;
  standardState: StandardStateName | null;
  reason: SdrReason | null;
  /**
   * The pipeline instance that reads the device while it starts or runs, and the settings that may
   * change now while it does (ADR-029, task 262; absent from an older server, read as none).
   */
  owner: { pipeline: string; liveSettings?: SdrLiveSetting[] } | null;
}

/** A setting a running pipeline lets change (ADR-029). */
export type SdrLiveSetting = 'gain' | 'agc' | 'biasTee';

/** Where the capabilities of a device come from, as the list says it. */
export type SdrCapabilitiesState = 'live' | 'lastKnown' | 'unknown';

/** The receiver a remote server served the last time it answered (the serial is masked). */
export interface SdrRemoteServer {
  manufacturer: string;
  model: string;
  serial: string | null;
}

/** What the list says of a remote SDR source (task 283, ADR-034). */
export interface SdrRemoteSource {
  /** Identifier of the source in `sdr.remoteSources`. */
  sourceId: string;
  name: string;
  /** `rtltcp` or `spyserver`. */
  protocol: string;
  host: string;
  port: number;
  /** State of the driver of the protocol in this build: `Unsupported` or `Not Implemented` means it cannot be opened. */
  driverState: StandardStateName;
  driverReason: SdrReason | null;
  /** Why the last attempt to reach the server failed; `null` before any attempt and after one that answered. */
  unreachable: SdrReason | null;
  /** The receiver behind the address the last time the server answered; `null` before the first answer. */
  server: SdrRemoteServer | null;
  /** Reconnection attempts since the source was lost; 0 when it is not reconnecting. */
  attempt: number;
  /** Milliseconds until the next attempt when the answer was made; `null` when none is waited for. */
  nextAttemptInMs: number | null;
}

/** One device of the list: detected, or configured and not detected. */
export interface SdrDevice {
  /** Identifier, also the key of the entry in `sdr.devices`. */
  id: string;
  driver: string;
  /** `null` for a device that is not detected. */
  manufacturer: string | null;
  model: string | null;
  /** Masked: at most its last four characters. */
  serial: string | null;
  /** `null`: no driver reports a firmware version yet. */
  firmware: string | null;
  simulated: boolean;
  stableIdentifier: boolean | null;
  detected: boolean;
  /** Whether the device has an entry in `sdr.devices`. */
  configured: boolean;
  availability: SdrAvailability;
  capabilities: SdrCapabilitiesState;
  /** Where a remote source is and how it is doing; `null` or absent for a device that is not one. */
  remote?: SdrRemoteSource | null;
}

export interface SdrDriverStatus {
  id: string;
  state: StandardStateName;
  reason: SdrReason | null;
  devices: number;
  scanPostponed: boolean;
}

/** Body of `GET /api/v1/sdr/devices`. */
export interface SdrDeviceList {
  revision: number;
  /** RFC 3339, UTC; `null` before the first scan. */
  lastScan: string | null;
  scanIntervalSeconds: number;
  devices: SdrDevice[];
  drivers: SdrDriverStatus[];
}

/** Data of the `sdr.devices` channel: the list, and what entered and left it since the last message. */
export interface SdrDevicesChanged extends SdrDeviceList {
  event: 'devicesChanged';
  detected: string[];
  removed: string[];
}

/** Body of `POST /api/v1/sdr/devices/rescan`. */
export interface SdrRescan extends SdrDeviceList {
  scan: {
    added: number;
    removed: number;
    changed: number;
    /** Drivers whose scan was postponed because one of their units streams. */
    postponedDrivers: string[];
  };
}

export interface SdrValueRange {
  min: number;
  max: number;
  /** `null` for a continuous range. */
  step: number | null;
}

/** The accepted values of a setting: a discrete list or ranges. */
export type SdrValueSet =
  | { kind: 'list'; values: number[] }
  | { kind: 'ranges'; ranges: SdrValueRange[] };

export type SdrGainScale =
  | { kind: 'decibels'; values: SdrValueSet }
  | { kind: 'index'; max: number };

export interface SdrGainStage {
  name: string;
  scale: SdrGainScale;
}

export interface SdrGainPreset {
  name: string;
  maxIndex: number;
}

export interface SdrGainModel {
  stages: SdrGainStage[];
  overall: SdrValueSet | null;
  presets: SdrGainPreset[];
}

export interface SdrBiasTee {
  supported: boolean;
  /** Whether the driver reads the real state back; `null` without a Bias-T. */
  readback: boolean | null;
  voltageMv: number | null;
  maxCurrentMa: number | null;
  /** English sentences written by the driver. */
  limitations: string[];
}

export type SdrSampleFormat = 'cu8' | 'cs16' | 'cf32';

export interface SdrStreamFormat {
  format: SdrSampleFormat;
  resolutionBits: number | null;
}

export interface SdrStreamingChanges {
  frequency: boolean;
  sampleRate: boolean;
  bandwidth: boolean;
  gain: boolean;
  agc: boolean;
  biasTee: boolean;
}

export type SdrSettingKind = 'bool' | 'integer' | 'float' | 'choice';

/** A setting particular to a model, described by the driver. */
export interface SdrDeviceSetting {
  key: string;
  label: string;
  kind: SdrSettingKind;
  min: number | null;
  max: number | null;
  step: number | null;
  choices: string[];
  default: boolean | number | string;
}

/** What the unit supports, as its driver reported it. */
export interface SdrCapabilities {
  revision: number;
  frequencies: SdrValueSet;
  sampleRates: SdrValueSet;
  /** `null`: the bandwidth cannot be set. */
  bandwidths: SdrValueSet | null;
  gain: SdrGainModel;
  /** Empty: no AGC. */
  agcModes: string[];
  biasTee: SdrBiasTee;
  temperatureSensor: boolean;
  formats: SdrStreamFormat[];
  streamingChanges: SdrStreamingChanges;
  deviceSettings: SdrDeviceSetting[];
}

/** Where the capabilities of an answer were read. */
export type SdrCapabilitiesSource = 'live' | 'probed' | 'lastKnown' | 'unknown';

/** Body of `GET /api/v1/sdr/devices/{id}/capabilities` and `POST …/probe`. */
export interface SdrCapabilitiesAnswer {
  device: string;
  source: SdrCapabilitiesSource;
  /** RFC 3339, UTC; `null` when they were never read. */
  observedAt: string | null;
  /** `null` when they were never read: nothing is guessed from the model. */
  capabilities: SdrCapabilities | null;
}

/** Name of the channel that tells the gallery the product index changed (task 088). */
export const PRODUCTS_CHANNEL = 'products.indexed';

/** Reception status of a product, as the index stores it. */
export type ProductStatus = 'complete' | 'incomplete' | 'in_progress' | 'unknown' | 'reduced';

/** One indexed product (`GET /api/v1/products`). A value the product does not carry is `null`. */
export interface ProductItem {
  readonly id: string;
  readonly satellite: string | null;
  readonly channel: string | null;
  readonly region: string | null;
  readonly productType: string;
  readonly format: string | null;
  readonly status: ProductStatus;
  readonly media: 'image' | 'other';
  /** UTC time of the product, or of its reception when `timeFromReception`. */
  readonly time: string;
  readonly timeFromReception: boolean;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  readonly bitDepth: number | null;
  readonly reception: string | null;
  /**
   * The satellite of the reception that relayed the image when the image is of another satellite (a GOES-18
   * image received through a GOES-19 reception, task 243); absent otherwise.
   */
  readonly relayedVia?: string | undefined;
  /**
   * The identifier of the received product this one was made from, when it is an enhanced version (task 096: its
   * product type is `enhanced`); absent for a received product.
   */
  readonly derivedFrom?: string | undefined;
  /**
   * The rule of automatic enhanced products that made this derived version (task 249): each rule is a product line of
   * its own. Absent for a received product and a version made by hand.
   */
  readonly rule?: string | undefined;
  /**
   * The name the product is shown under when it has neither a rule nor a channel (task 270): the ABI level 2 product,
   * the recipe of a composite, the line of an animation, the name of a weather graphic. Absent for a product indexed
   * before the title existed and for one nothing names.
   */
  readonly title?: string | undefined;
  readonly sizeBytes: number;
  readonly indexedAt: string;
  /** What was received of a product that is incomplete or in progress (task 094); absent for the others. */
  readonly completeness?: ProductCompleteness | undefined;
}

/** The counts of segments of an incomplete image: the real ones, `null` where the product does not say. */
export interface ProductCompleteness {
  readonly segmentsReceived: number | null;
  readonly segmentsExpected: number | null;
}

/** One part of an image that holds no received data, in pixels from the top left (task 094). */
export interface CoverageRegion {
  readonly x: number;
  readonly y: number;
  readonly width: number;
  readonly height: number;
  /** `missing`: never received; `recovered-fill`: fill the receiver put where packets were lost. */
  readonly kind: 'missing' | 'recovered-fill';
}

/** `GET /api/v1/products/{id}/coverage`: which parts of an image were received (task 094). */
export interface ProductCoverage {
  readonly id: string;
  readonly status: ProductStatus;
  /** Whether the product says which parts are missing; `false` is unknown, never complete. */
  readonly known: boolean;
  readonly segmentsExpected: number | null;
  readonly segmentsReceived: number | null;
  readonly missingSegments: readonly number[];
  readonly missingRegions: readonly CoverageRegion[];
  /** `false` when the producer summarized part of the list: not every missing region is listed. */
  readonly regionsComplete: boolean;
  readonly missingLines: number | null;
  readonly filledLines: number | null;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  /** How reception of the image ended, as the producer named it, or `null`. */
  readonly closedBy: string | null;
  readonly reason: string | null;
}

/**
 * One parent of an RGB composition (task 104) or of a composite (task 247): the role or the slot it feeds and the
 * original. A parent has the role (a composition) or the slot (a composite).
 */
export interface ParentRef {
  readonly role?: 'red' | 'green' | 'blue' | undefined;
  readonly slot?: string | undefined;
  readonly id: string;
}

/** `GET /api/v1/products/{id}`: one product with what the list leaves out. */
export interface ProductDetail extends ProductItem {
  /**
   * The parents of an RGB composition, red first (task 104), or of a composite, base first (task 247); `derivedFrom` is the
   * first one. Absent for every other product and in the lists.
   */
  readonly derivedFromAll?: readonly ParentRef[] | undefined;
  /** Checksum of the stored file, in the algorithm named next to it. */
  readonly checksum: string;
  readonly checksumAlgorithm: string;
  /** The plugin that produced the product. */
  readonly plugin: string;
  /** What a reduction replaced and how (task 224); absent for a product that was never reduced. */
  readonly reduction?: ProductReduction | undefined;
}

/** What a reduced original was before the reduction (task 224). */
export interface ProductReductionPrevious {
  readonly sizeBytes: number;
  readonly widthPx: number;
  readonly heightPx: number;
  /** SHA-256 of the bytes that were replaced. */
  readonly checksum: string;
  /** The reception status the original had. */
  readonly status: string;
  readonly format: string;
  readonly bitDepth?: number | undefined;
}

/** The parameters of a reduction, the new dimensions and what the original was (task 224). */
export interface ProductReduction {
  /** Width and height were divided by this: 1, 2 or 4. */
  readonly scaleDivisor: number;
  readonly encoding: 'jpeg' | 'webpLossless';
  /** The JPEG quality; absent for the lossless encoding. */
  readonly quality?: number | undefined;
  /** Whether the samples went through the display mapping (an original of more than 8 bits). */
  readonly toneMapped: boolean;
  readonly widthPx: number;
  readonly heightPx: number;
  readonly format: string;
  /** UTC. */
  readonly at: string;
  readonly previous: ProductReductionPrevious;
}

/** The criteria a list can be sorted by (task 092): the first is the date and time. */
export const SORT_KEYS = ['time', 'satellite', 'channel', 'region', 'type', 'format', 'status'] as const;
export type SortKey = (typeof SORT_KEYS)[number];

/** The criteria a list can be grouped by (task 092). */
export const GROUP_KEYS = ['date', 'satellite', 'channel', 'region', 'type', 'format', 'status', 'rule'] as const;
export type GroupKey = (typeof GROUP_KEYS)[number];

/** One group of a grouped list: its value (`null` where the criterion is unknown) and how many products it holds. */
export interface ProductGroup {
  /** For the date, the UTC day as `YYYY-MM-DD`; for the rest, as the index holds it. */
  readonly value: string | null;
  readonly count: number;
}

/** The groups of a grouped list, in the order of the list. */
export interface ProductGroups {
  readonly by: GroupKey;
  readonly items: readonly ProductGroup[];
  /** There are more groups than `items` holds. */
  readonly truncated: boolean;
}

/** `GET /api/v1/products`: one page and the total over every page. */
export interface ProductList {
  readonly items: readonly ProductItem[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  readonly nextCursor: string | null;
  /** Present when the list was grouped (`group`): every group with its count over every page. */
  readonly groups?: ProductGroups;
}

/** A value of a criterion and how many products have it under the other filters. */
export interface FacetValue {
  readonly value: string;
  readonly count: number;
}

export interface Facet {
  readonly values: readonly FacetValue[];
  /** There are more values than the list holds. */
  readonly truncated: boolean;
}

/** A text in both languages of the interface (`swr-product-catalog/1`, task 218). */
export interface LocalizedText {
  readonly en: string;
  readonly 'pt-BR': string;
}

/** A product kind of `GET /api/v1/catalog`; `described` is false when only the index knows the value. */
export type CatalogKind =
  | {
      readonly described: true;
      readonly id: string;
      readonly name: LocalizedText;
      readonly description: LocalizedText;
      readonly virtualChannels: readonly number[];
      readonly nominalRepeatMinutes: number | null;
      readonly source: string;
      readonly verifiedOn: string;
      readonly count: number;
      readonly latest: string | null;
    }
  | { readonly described: false; readonly id: string; readonly count: number; readonly latest: string | null };

/** The description of one channel of an instrument, as the plugin documents it. */
export interface ChannelDescription {
  readonly instrument: string;
  readonly number: number;
  readonly wavelengthMicrometers: number;
  readonly category: string;
  readonly shortName: LocalizedText;
  readonly shows: LocalizedText;
  readonly uses: LocalizedText;
  readonly transmissions: readonly string[];
  readonly source: string;
  readonly verifiedOn: string;
}

/** A channel of `GET /api/v1/catalog` with its counts. */
export type CatalogChannel =
  | ({
      readonly described: true;
      readonly id: string;
      readonly count: number;
      readonly latest: string | null;
      readonly carriedByActiveTransmission: boolean;
    } & ChannelDescription)
  | {
      readonly described: false;
      readonly id: string;
      readonly count: number;
      readonly latest: string | null;
      readonly carriedByActiveTransmission: false;
    };

/** One satellite of the catalog. */
export interface CatalogSatellite {
  readonly id: string;
  readonly name: string;
  readonly activeTransmission: string | null;
  readonly productKinds: readonly CatalogKind[];
  readonly channels: readonly CatalogChannel[];
}

/** `GET /api/v1/catalog` (task 218). */
export interface ProductCatalog {
  readonly satellites: readonly CatalogSatellite[];
}

/** `GET /api/v1/products/facets`: the values present in the index under the other filters (task 092). */
export interface ProductFacets {
  readonly satellite: Facet;
  readonly channel: Facet;
  readonly region: Facet;
  readonly type: Facet;
  readonly format: Facet;
  readonly status: Facet;
  /** The rules of automatic enhanced products (task 249); absent from an older server. */
  readonly rule?: Facet | undefined;
  /** UTC; `null` when no product matches. */
  readonly earliest: string | null;
  readonly latest: string | null;
}

/**
 * `GET /api/v1/products/{id}/tiles`: the manifest of the tile pyramid of an image (format
 * `swr-tiles/1`). Level `levels - 1` is the image at full size; each level below is half the one
 * above, rounded up; level 0 fits in one tile. Edge tiles are smaller than `tileSize`.
 */
export interface TilesManifest {
  readonly format: 'swr-tiles/1';
  readonly width: number;
  readonly height: number;
  readonly tileSize: number;
  readonly levels: number;
  /** `jpeg`, or `png` for the tiles of a colour version that has transparency (task 251). */
  readonly encoding: 'jpeg' | 'png';
  /** JPEG quality the tiles were encoded with (not used by a `png` pyramid). */
  readonly quality: number;
  /** SHA-256 of the original the pyramid was made from. */
  readonly sourceChecksum: string;
}

/** `GET /api/v1/products/{id}/neighbors`: where a product stands in a listing (task 091). */
export interface ProductNeighbors {
  /** The product before it in the listing, or `null` for the first. */
  readonly previous: string | null;
  /** The product after it in the listing, or `null` for the last. */
  readonly next: string | null;
  /** Its place in the listing, starting at 1. */
  readonly position: number;
  /** How many products the listing holds. */
  readonly total: number;
}

/** One header of the file as it was delivered with the product (task 093); the value is text, never markup. */
export interface SourceHeader {
  /** The name as stored. */
  readonly name: string;
  readonly value: string;
  /** The value was cut to its limit. */
  readonly truncated: boolean;
  /** Characters of the value were replaced (invalid encoding or control characters). */
  readonly replaced: boolean;
}

/** What the values of an image measure, as far as the server names it (task 244). */
export type CalibrationQuantity = 'brightness_temperature' | 'reflectance_factor' | 'other';

/**
 * The physical value of the counts of an image, from its image data function (task 244). Absent
 * (`null`) when the product has none: it then has no physical value, and none is shown.
 */
export interface ProductCalibration {
  readonly quantity: CalibrationQuantity;
  /** The quantity name the product gives, `""` when it has none. */
  readonly name: string;
  /** The unit the product gives: `K`, `mm`, `1` (unitless), `""` when it has none. */
  readonly unit: string;
  readonly bitsPerPixel: number;
  /** The way the value goes as the count grows: brightness temperature channels are `decreasing`. */
  readonly direction: 'increasing' | 'decreasing';
  readonly minValue: number;
  readonly maxValue: number;
  /** The count the producer gives to lines it did not receive, when it says so. */
  readonly fillCount: number | null;
  /** The value of each count (`2^bitsPerPixel` entries); `null` where none is defined. */
  readonly values: readonly (number | null)[];
}

/**
 * The native geostationary navigation of an image (task 245), from its navigation record and the GOES-R fixed grid
 * of its ancillary text. Absent (`null`) when the image is not georeferenced: nothing is guessed.
 */
export interface ProductNavigation {
  /** The projection name of the navigation record, e.g. `geos(-75.0)`. */
  readonly projection: string;
  /** Degrees east. */
  readonly subSatelliteLongitude: number;
  readonly sweepAxis: 'x' | 'y';
  /** Where the pixel angles come from. */
  readonly source: 'fixed_grid' | 'navigation_record';
  readonly columnOriginRad: number;
  readonly columnStepRad: number;
  readonly lineOriginRad: number;
  readonly lineStepRad: number;
  readonly semiMajorAxisM: number;
  readonly semiMinorAxisM: number;
  readonly perspectivePointHeightM: number;
}

/**
 * Where a pixel of a georeferenced image is on Earth (task 245). Off the disk (space around the Earth) there is no
 * ground point.
 */
export type PixelLocation =
  | {
      readonly onDisk: true;
      /** Degrees, geodetic, north positive. */
      readonly latitude: number;
      /** Degrees, east positive, -180 to 180. */
      readonly longitude: number;
      /** Geometric elevation of the Sun at the image time, degrees; absent when the product has no time of its own. */
      readonly sunElevation?: number;
    }
  | { readonly onDisk: false };

/** A source of a derived version (task 292): the product, its role or slot in the recipe (`""` for a chain) and its channel. */
export interface DerivedSource {
  readonly id: string;
  readonly role: string;
  readonly channel: string | null;
}

/**
 * The pixel of the source a derived version takes its value from (task 292): the source pixel whose area holds the centre
 * of the pointed pixel, and its count as transmitted.
 */
export interface SourcePixel extends DerivedSource {
  readonly x: number;
  readonly y: number;
  readonly count: number;
  /** `false` when the line of the source was not received. */
  readonly received: boolean;
}

/** What every answer of `GET /api/v1/products/{id}/pixel` carries. */
interface ProductPixelBase {
  readonly id: string;
  readonly x: number;
  readonly y: number;
  /** `false` for a line that was never received: the count is the fill value, not a measurement. */
  readonly received: boolean;
  /**
   * Where the pixel is on Earth (task 245); absent when the product is not georeferenced. A derived version gives it in
   * the navigation it inherits (task 292).
   */
  readonly location?: PixelLocation;
  /** A derived version (task 292): the source pixel its value comes from; absent when it has none there. */
  readonly source?: SourcePixel;
}

/** The count of one pixel of a grayscale image: the original as transmitted (task 244). */
export interface GrayPixel extends ProductPixelBase {
  readonly count: number;
  readonly channels?: undefined;
  readonly color?: undefined;
}

/**
 * The colour of one pixel of a colour version (task 251): red, green, blue and, with 4 channels, alpha, each 0 to
 * 255. A colour is not a measurement, so the answer has no count and no physical value.
 */
export interface ColourPixel extends ProductPixelBase {
  readonly channels: 3 | 4;
  readonly color: readonly number[];
  readonly count?: undefined;
}

/** `GET /api/v1/products/{id}/pixel`: one pixel, as a count (grayscale) or as a colour (a colour version). */
export type ProductPixel = GrayPixel | ColourPixel;

/** `GET /api/v1/products/{id}/metadata`: everything recorded about a product, in sections (task 093). */
export interface ProductMetadata {
  readonly id: string;
  readonly product: {
    readonly satellite: string | null;
    readonly channel: string | null;
    readonly region: string | null;
    readonly productType: string;
    readonly format: string | null;
    readonly status: ProductStatus;
    readonly time: string;
    /** The time is the time of reception because the product carries none: a fallback. */
    readonly timeFromReception: boolean;
    readonly widthPx: number | null;
    readonly heightPx: number | null;
    readonly bitDepth: number | null;
  };
  readonly file: {
    readonly format: string | null;
    readonly sizeBytes: number;
    readonly checksum: string;
    readonly checksumAlgorithm: string;
    /** Inside the data root; `null` when it cannot be shown. Never an absolute path. */
    readonly path: string | null;
    readonly storedAt: string;
  };
  readonly reception: {
    readonly reception: string | null;
    readonly status: ProductStatus;
    readonly plugin: string;
  };
  readonly sourceHeaders: readonly SourceHeader[];
  readonly derivedVersions: readonly {
    readonly id: string;
    readonly kind: string;
    readonly sizeBytes: number;
    readonly createdAt: string;
  }[];
  /** The physical value of the counts (task 244); `null` or absent when the product has none. */
  readonly calibration?: ProductCalibration | null;
  /** The native navigation (task 245); `null` or absent when the image is not georeferenced. */
  readonly navigation?: ProductNavigation | null;
  /** A derived image only (task 292): what it inherits from its sources. */
  readonly inherited?: InheritedSources;
}

/**
 * What a derived image inherits from its sources (task 292): the source whose navigation it is drawn on, and the
 * calibrated source its values under the cursor come from, each with the reason (a stable English sentence) when
 * there is none.
 */
export interface InheritedSources {
  readonly navigationFrom?: DerivedSource;
  readonly navigationReason?: string;
  readonly valuesFrom?: DerivedSource & { readonly calibration: ProductCalibration };
  readonly valuesReason?: string;
}

/** One event in the history of a product (task 093). The set of types is open. */
export interface HistoryEntry {
  /** The position in the history of the product, from 1. */
  readonly seq: number;
  /** UTC. */
  readonly time: string;
  /** A stable identifier: `received`, `stored`, `indexed`, `status_changed`, `reindexed`, `rendition_created`, `exported`, or a later one. */
  readonly type: string;
  readonly detail: Readonly<Record<string, unknown>>;
}

/** `GET /api/v1/products/{id}/history`: a page of the history, newest first. */
export interface ProductHistory {
  readonly items: readonly HistoryEntry[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
}

/** One derived version a product can be downloaded as (task 095). */
export interface DerivedExport {
  /** `display` for the display rendition, else the identifier of the stored file. */
  readonly id: string;
  /** What it is: `display-rendition`, or the product type of a stored file. */
  readonly kind: string;
  readonly format: string | null;
  readonly widthPx: number | null;
  readonly heightPx: number | null;
  readonly sizeBytes: number;
  readonly createdAt: string;
  /** The name the download is offered under. */
  readonly fileName: string;
  /** SHA-256 of the file, when the store holds one. */
  readonly checksum: string | null;
  readonly checksumAlgorithm: string | null;
  /** The file is on disk now. */
  readonly available: boolean;
}

/** `GET /api/v1/products/{id}/exports`: the original and the derived versions of a product (task 095). */
export interface ProductExports {
  readonly original: {
    readonly fileName: string;
    readonly format: string | null;
    readonly sizeBytes: number;
    readonly checksum: string;
    readonly checksumAlgorithm: string;
    readonly status: ProductStatus;
    /** The product is not complete: the file is what was received. */
    readonly incomplete: boolean;
    /** The file is on disk now; `false` says the index and the disk disagree. */
    readonly available: boolean;
  };
  readonly derived: readonly DerivedExport[];
}

/** One card of `GET /api/v1/products/latest`: the newest image of a product kind, channel and region (task 220). */
export interface LatestProduct {
  readonly id: string;
  readonly satellite: string | null;
  readonly productType: string;
  readonly channel: string | null;
  readonly region: string | null;
  /** UTC time of the product, or of its reception when it carries none. */
  readonly time: string;
  readonly status: ProductStatus;
  readonly width: number | null;
  readonly height: number | null;
  /** The rule of automatic enhanced products that made it (task 249): each rule is a line of its own. */
  readonly rule?: string | undefined;
  /** The name it is shown under when it has neither a rule nor a channel (task 270). */
  readonly title?: string | undefined;
}

/** `GET /api/v1/products/latest?satellite=<id>`: at most 200 rows. */
export interface LatestProducts {
  readonly satellite: string;
  readonly items: readonly LatestProduct[];
}

/** One frame of `GET /api/v1/products/series` (task 221). */
export interface SeriesFrame {
  readonly id: string;
  /** UTC time of the product, or of its reception when it carries none. */
  readonly time: string;
  readonly status: ProductStatus;
}

/** An interval of a series in which frames of the product are missing (task 221). */
export interface SeriesGap {
  readonly from: string;
  readonly to: string;
  /** How many frames the nominal repeat time says should have arrived in between. */
  readonly missingFrames: number;
}

/** `GET /api/v1/products/series`: the frames of one product in a time range, oldest first, and the gaps between them. */
export interface ProductSeries {
  readonly frames: readonly SeriesFrame[];
  readonly gaps: readonly SeriesGap[];
  /** More frames matched than were returned: the newest ones are. */
  readonly truncated: boolean;
}

/** The product and the time range of a series request; an unknown channel or region is `null`. */
export interface SeriesQuery {
  readonly satellite: string;
  readonly productType: string;
  readonly channel: string | null;
  readonly region: string | null;
  /** RFC 3339 UTC, included. */
  readonly from: string;
  /** RFC 3339 UTC, excluded. */
  readonly to: string;
  /** The rule whose outputs form the series (task 249); `null` or absent: the products no rule made. */
  readonly rule?: string | null | undefined;
}

/** Name of the channel that carries the progress of animation exports (task 222). */
export const ANIMATION_EXPORT_CHANNEL = 'animation.export';

/** A closed range of whole numbers the server accepts. */
export interface AnimationLimitRange {
  readonly min: number;
  readonly max: number;
}

/** What the server accepts for an animation export (task 222). */
export interface AnimationLimits {
  readonly fps: AnimationLimitRange;
  readonly maxSide: AnimationLimitRange;
  readonly dwellLastMs: AnimationLimitRange;
  readonly defaultFps: number;
  readonly defaultMaxSide: number;
  readonly defaultDwellLastMs: number;
  /** The most frames one export takes. */
  readonly maxFrames: number;
  /** The largest file an export may make, in bytes. */
  readonly maxExportBytes: number;
}

/** One layout of a multi-panel animation and how many panels it holds (task 250). */
export interface CompositionLayoutInfo {
  readonly id: string;
  readonly panels: number;
}

/** What the server accepts for a comparison animation or a contact sheet (task 250). */
export interface CompositionCapabilities {
  readonly layouts: readonly CompositionLayoutInfo[];
  readonly transitionStyles: readonly string[];
  /** The formats of a contact sheet. */
  readonly sheetFormats: readonly string[];
  /** The most pictures of a contact sheet and panels of the biggest layout. */
  readonly maxPanels: number;
  readonly holdMs: AnimationLimitRange;
  readonly transitionMs: AnimationLimitRange;
  readonly defaultHoldMs: number;
  readonly defaultTransitionMs: number;
  /** Capped by the hardware profile of the station: it, not the one of the export limits, is the size of a composition. */
  readonly maxSide: AnimationLimitRange;
  /** The most frames a transition animation has. */
  readonly maxOutputFrames: number;
  /** How far, in seconds, the frame of one line may be from the scan of the first line to be matched to it. */
  readonly toleranceSeconds: number;
}

/** `GET /api/v1/animations/capabilities`: the formats the server can make and its limits. */
export interface AnimationCapabilities {
  /** GIF is made by the server itself and is always available. */
  readonly gif: boolean;
  readonly mp4: {
    readonly state: 'available' | 'unsupported';
    /** Why MP4 is not available; `null` when it is. */
    readonly reason: string | null;
    /** The encoder the server uses; `null` when there is none. */
    readonly encoder: string | null;
  };
  readonly limits: AnimationLimits;
  readonly composition: CompositionCapabilities;
}

export type AnimationExportFormat = 'gif' | 'mp4';
/** The format of a job: an animation is a GIF or an MP4, a contact sheet a PNG or a JPEG. */
export type AnimationJobFormat = AnimationExportFormat | 'png' | 'jpeg';

/** The series an export is made from; a product without a channel or region leaves it out or empty. */
export interface AnimationExportSeries {
  readonly satellite: string;
  readonly productType: string;
  readonly channel?: string | undefined;
  readonly region?: string | undefined;
  readonly rule?: string | undefined;
  /** RFC 3339 UTC, included. */
  readonly from: string;
  /** RFC 3339 UTC, excluded. */
  readonly to: string;
}

/** Body of `POST /api/v1/animations/exports`. */
export interface AnimationExportRequest {
  readonly series: AnimationExportSeries;
  /** The frames to export, oldest first; absent: every frame of the series. */
  readonly frameIds?: readonly string[] | undefined;
  readonly fps?: number | undefined;
  readonly maxSide?: number | undefined;
  readonly format?: AnimationExportFormat | undefined;
  readonly dwellLastMs?: number | undefined;
  /** Writes the time of each picture on its frame. */
  readonly writeTimes?: boolean | undefined;
  /** Minutes east of UTC of the local time written beside it; absent: UTC only. */
  readonly utcOffsetMinutes?: number | undefined;
}

/** One product line of a composition: the product type, channel and region (and the rule of automatic enhanced products) of a series. */
export interface CompositionLine {
  readonly satellite: string;
  readonly productType: string;
  /** Omitted for a product that has no channel. */
  readonly channel?: string | undefined;
  /** Omitted for a product that has no region. */
  readonly region?: string | undefined;
  readonly rule?: string | undefined;
  /** Text shown on the panel, at most 64 bytes. */
  readonly label?: string | undefined;
}

export type CompositionLayout = 'side' | 'grid2x2' | 'grid3x3';
export type TransitionStyle = 'crossfade' | 'wipe';
export type SheetFormat = 'png' | 'jpeg';

/** The time range of a composition: RFC 3339 UTC, `to` excluded, at most seven days. */
export interface CompositionRange {
  readonly from: string;
  readonly to: string;
}

/** Several lines side by side or in a grid, one animation (task 250). */
export interface PanelsCompositionRequest {
  readonly kind: 'panels';
  readonly range: CompositionRange;
  readonly lines: readonly CompositionLine[];
  readonly layout: CompositionLayout;
  readonly fps?: number | undefined;
  readonly maxSide?: number | undefined;
  readonly format?: AnimationExportFormat | undefined;
  readonly dwellLastMs?: number | undefined;
}

/** Two lines, the first changing into the second once for every scan (task 250). */
export interface TransitionCompositionRequest {
  readonly kind: 'transition';
  readonly range: CompositionRange;
  readonly lines: readonly [CompositionLine, CompositionLine];
  readonly transition?:
    | {
        readonly style?: TransitionStyle | undefined;
        readonly holdMs?: number | undefined;
        readonly transitionMs?: number | undefined;
      }
    | undefined;
  readonly fps?: number | undefined;
  readonly maxSide?: number | undefined;
  readonly format?: AnimationExportFormat | undefined;
}

/** Renditions of one scan on one picture (task 250). */
export interface ContactSheetCompositionRequest {
  readonly kind: 'contactSheet';
  /** Two to nine products of one scan, in the order they are shown. */
  readonly productIds: readonly string[];
  /** One for each product, `null` for none. */
  readonly labels?: readonly (string | null)[] | undefined;
  readonly maxSide?: number | undefined;
  readonly format?: SheetFormat | undefined;
}

/** Body of `POST /api/v1/animations/compositions`, a union tagged by `kind`. */
export type AnimationCompositionRequest =
  | PanelsCompositionRequest
  | TransitionCompositionRequest
  | ContactSheetCompositionRequest;

export type AnimationExportState = 'queued' | 'running' | 'done' | 'failed' | 'cancelled';

/** An animation export or composition job: the answer of the job endpoints and the message of `animation.export`. */
export interface AnimationExportJob {
  readonly id: string;
  readonly state: AnimationExportState;
  readonly format: AnimationJobFormat;
  readonly framesDone: number;
  readonly framesTotal: number;
  readonly framesSkipped: number;
  /** The product the finished animation was stored as; `null` until `done`. */
  readonly productId: string | null;
  readonly error: { readonly code: string; readonly message: string } | null;
  /** RFC 3339, UTC. */
  readonly queuedAt: string;
  /**
   * The second output, the copy with the watermark (task 395): `notAsked` when no watermark covers the job, `encoding`
   * while the copy is made (the frame counter then starts again), `made`, or `failed` (the original is stored).
   */
  readonly marked?: AnimationMarkedState | undefined;
  /** Why there is no marked copy, when `marked` is `failed`. */
  readonly markedError?: string | null | undefined;
}

export type AnimationMarkedState = 'notAsked' | 'encoding' | 'made' | 'failed';

/** What `DELETE /api/v1/animations/exports/{id}` did: stopped it, asked a running one to stop, or found it finished. */
export interface AnimationExportCancelled {
  readonly outcome: 'cancelled' | 'requested' | 'finished';
  readonly job: AnimationExportJob;
}

/** A notice of the `products.indexed` channel. */
export interface ProductsChanged {
  readonly event: 'indexed' | 'updated' | 'removed' | 'reindexed';
  readonly id: string | null;
}

/**
 * The filters of a list of products, in the words of the API (task 092). A criterion with several
 * values matches a product that has any of them; the time of day is UTC, as `HH:MM`; `from` and `to`
 * are RFC 3339 instants in UTC (`to` exclusive).
 */
export interface ProductFilters {
  readonly satellite?: readonly string[];
  readonly channel?: readonly string[];
  readonly region?: readonly string[];
  readonly type?: readonly string[];
  readonly format?: readonly string[];
  readonly status?: readonly ProductStatus[];
  /** The rules of automatic enhanced products (task 249). */
  readonly rule?: readonly string[];
  readonly from?: string;
  readonly to?: string;
  readonly timeFrom?: string;
  readonly timeTo?: string;
}

/** What a list of products can be asked for (the gallery asks for the images, newest first by default). */
export interface ProductQuery extends ProductFilters {
  readonly media?: 'image' | 'other';
  readonly limit: number;
  readonly offset: number;
  /** Default `time`. */
  readonly sort?: SortKey;
  /** Default `desc` for the time, `asc` for the rest. */
  readonly order?: 'asc' | 'desc';
  readonly group?: GroupKey;
}

/** Name of the channel that carries the state of every pipeline instance. */
export const PIPELINES_CHANNEL = 'pipelines.state';

/** Why an instance or a stage is in a state: a translation key plus the values it mentions. */
export interface PipelineReason {
  /** Stable machine-readable code. */
  code: string;
  /** Translation key of the text, for example `pipelines.reason.noInput`. */
  key: string;
  stage: string | null;
  attempt: number | null;
}

/** A standard state of an instance or a stage with its reason and the moment it was entered. */
export interface PipelineState {
  name: StandardStateName;
  reason: PipelineReason | null;
  /** RFC 3339, UTC. */
  since: string;
}

/** The last failure of an instance. `message` is a technical text in English. */
export interface PipelineLastError {
  code: string;
  message: string;
  time: string;
}

/** An instance as the list shows it. */
export interface PipelineSummary {
  name: string;
  plugin: string;
  pipeline: string;
  /** Identifier of the device the instance reads from. */
  source: string;
  satellite: string | null;
  autostart: boolean;
  state: PipelineState;
  lastError: PipelineLastError | null;
  /**
   * The saved definition differs from the one the running instance uses (or the instance is no
   * longer saved); it applies when the instance restarts (task 232, additive to v1).
   */
  restartNeeded?: boolean;
}

/** Body of `GET /api/v1/pipelines` and data of the `pipelines.state` channel. */
export interface PipelineList {
  instances: PipelineSummary[];
}

/** A parameter of a stage: its descriptor and the value in effect. */
export interface PipelineParameter extends PluginParameter {
  value: boolean | number | string;
}

export interface PipelineStage {
  id: string;
  kind: string;
  /** `null` until the instance was started once. */
  name: string | null;
  version: string | null;
  state: PipelineState | null;
  parameters: PipelineParameter[];
}

/** One change of state of the instance or of one of its stages. */
export interface PipelineTransition {
  sequence: number;
  /** `null` for the pipeline as a whole. */
  stage: string | null;
  previous: StandardStateName;
  next: StandardStateName;
  reason: PipelineReason | null;
  time: string;
}

/** Body of `GET /api/v1/pipelines/{name}` and of every command on an instance. */
export interface PipelineDetail extends PipelineSummary {
  stages: PipelineStage[];
  history: PipelineTransition[];
}

/** One change of a parameter value, as `PUT /api/v1/pipelines/{name}/parameters` takes it. */
export interface PipelineParameterChange {
  stage: string;
  key: string;
  value: boolean | number | string;
}

/** The commands an instance accepts. */
export type PipelineCommand = 'start' | 'stop' | 'restart';

/** Name of the channel that carries the status of the SDR devices the station owns (task 159). */
export const SDR_STATUS_CHANNEL = 'sdr.status';

/** The settings a device reports as applied (the part the spectrum screen reads). */
export interface SdrAppliedSettings {
  frequencyHz: number;
  sampleRateSps: number;
  bandwidthHz: number | null;
  /** The gain as the driver reports it applied, in the shape of the request. Absent from an older server. */
  gain?: SdrAppliedGain;
  /** The AGC as applied; `mode` is `null` while it is off. */
  agc?: { mode: string | null };
}

/** The applied gain: exactly one of the three forms, as the status of a device reports it. */
export type SdrAppliedGain =
  | { overallDb: number }
  | { stages: { stage: string; db: number | null; index: number | null }[] }
  | { preset: string; index: number };

/** Status of one device (`GET /api/v1/sdr/devices/{id}/status`; the part the spectrum screen reads). */
export interface SdrDeviceStatus {
  device: string;
  state: { lifecycle: string | null; standardState: StandardStateName | null; reason: SdrReason | null };
  /** `null` while the device is not open or was never configured. */
  settings: SdrAppliedSettings | null;
  /** The Bias-T as the status reports it; absent from an older server. */
  biasTee?: SdrBiasTeeStatus;
  /** Temperature sensor of the unit; absent from an older server. */
  temperature?: SdrTemperature;
  /** Counters of the driver; `null` until the driver's status was read or when the unit cannot count. */
  sampleLoss?: SdrSampleLoss[] | null;
  /** Last error of a device operation since it was opened; absent from an older server. */
  lastError?: SdrReason | null;
  /** Reconnection attempts since the device was lost; absent from an older server. */
  reconnectAttempts?: number;
  /** `true` while another client controls the receiver (a SpyServer): the values are the server's; absent from an older server. */
  readOnly?: boolean;
  /** The remote part of the status (task 283); `null` or absent for a device that is not a remote source. */
  remote?: SdrRemoteStatus | null;
}

/** What the status says of a remote source. */
export interface SdrRemoteStatus {
  /** Milliseconds until the next reconnection attempt when the answer was made; `null` when none is waited for. */
  nextAttemptInMs: number | null;
  /** Bytes per second received from the server; `null` while nothing is received or it is not yet measured. */
  receivedBytesPerSecond: number | null;
}

/** Body of `POST /api/v1/sdr/remote-sources/{id}/test`: a server that cannot be reached is an answer, not an error. */
export interface SdrRemoteTest {
  sourceId: string;
  protocol: string;
  host: string;
  port: number;
  ok: boolean;
  elapsedMs: number;
  server: SdrRemoteServer | null;
  reason: SdrReason | null;
}

/** Bias-T of the status: whether the unit supports it, its state and where the state comes from. */
export interface SdrBiasTeeStatus {
  support: 'supported' | 'unsupported' | 'unknown';
  enabled: boolean | null;
  /** `read_back`: the unit reported it; `commanded`: the last command, not a measurement. */
  provenance: string | null;
  storedChoice: boolean | null;
}

/** Temperature of the unit: `supported` is `null` while its capabilities were never read. */
export interface SdrTemperature {
  supported: boolean | null;
  valueC: number | null;
}

/** One counter of lost samples, with the origin that says how it was obtained. */
export interface SdrSampleLoss {
  origin: 'reportedByLibrary' | 'detectedByDriver' | 'notObservable';
  events: number;
  samples: number;
}

/** Data of the `sdr.status` channel. */
export interface SdrStatusChanged {
  event: 'statusChanged';
  devices: SdrDeviceStatus[];
}

/** Gain in one of the three forms of the settings request. */
export type SdrGainRequest =
  | { overallDb: number }
  | { stages: ({ stage: string; db: number } | { stage: string; index: number })[] }
  | { preset: string; index: number };

/** Body of `PUT /api/v1/sdr/devices/{id}/settings`: the fields to change. */
export interface SdrSettingsRequest {
  frequencyHz?: number;
  sampleRateSps?: number;
  bandwidthHz?: number | null;
  gain?: SdrGainRequest;
  /** The AGC mode of the capabilities, or `null` for off. */
  agc?: { mode: string | null };
  /** The operator's explicit decision about the Bias-T; stored and applied again on connect. */
  biasTee?: boolean;
}

/** FFT configuration of a device's spectrum (task 048). */
export interface SpectrumConfig {
  fftSize: number;
  window: string;
  framesPerSecond: number;
  /** Averaging of the spectra on the server (task 052): `off`, `block` or `exponential`. */
  averageMode: string;
  /** Spectra of a block average. */
  averageCount: number;
  /** Time constant of the exponential average, milliseconds. */
  averageTimeConstantMs: number;
}

/** What the spectrum of a device accepts and its tap's counters. */
export interface SpectrumInfo {
  device: string;
  config: SpectrumConfig;
  limits: {
    fftSizeMin: number;
    fftSizeMax: number;
    maxFramesPerSecond: number;
    windows: string[];
    averageModes: string[];
    averageCountMin: number;
    averageCountMax: number;
    averageTimeConstantMinMs: number;
    averageTimeConstantMaxMs: number;
    widthMin: number;
    widthMax: number;
    widthDefault: number;
  };
  format: { version: number; floorDb: number; stepDb: number };
  status: { running: boolean };
}

/** The band whose signal quality is measured (task 055); absolute frequencies. */
export interface QualityBandRequest {
  centerHz: number;
  bandwidthHz: number;
}

/** A measurement of the quality band on one frame: every value is calculated from the spectrum. */
export interface SignalQualityMeasurement {
  /** RFC 3339 time of the frame. */
  time: string;
  frameSequence: number;
  /** The band measured: the one selected, cut to the span and to whole FFT bins. */
  band: { centerHz: number; bandwidthHz: number; bins: number };
  channelPowerDbfs: number;
  noisePowerDbfs: number;
  noiseDensityDbfsHz: number;
  snrDb: number;
  /** `null` when the SNR is too low to tell. */
  occupiedBandwidthHz: number | null;
  level: 'none' | 'weak' | 'usable' | 'good';
}

/** The signal quality resource of a device (task 055). */
export interface SignalQualityInfo {
  device: string;
  /** Always `calculated`: the values come from the spectrum, not from the hardware. */
  provenance: string;
  method: string;
  thresholds: {
    weakSnrDb: number;
    usableSnrDb: number;
    goodSnrDb: number;
    occupiedMinSnrDb: number;
    occupiedFraction: number;
    noiseCutDb: number;
    minBandBins: number;
  };
  band: QualityBandRequest | null;
  /** `null` while no band is selected, nobody watches the device or no frame was measured yet. */
  measurement: SignalQualityMeasurement | null;
}

// ---- antenna alignment (task 114) -----------------------------------------------------------

/** State of the spectrum source of the alignment signal. */
export type AlignmentSpectrumState = 'measuring' | 'waiting' | 'noBand' | 'noDevice' | 'notImplemented';

/** One value of the decoder, with where the monitor says it comes from. */
export interface AlignmentMetric {
  value: number | null;
  /** `measured`, `calculated` or `estimate`; `null` without a value. */
  provenance: string | null;
  sampledAt: string | null;
}

/** Body of `GET /api/v1/antenna/alignment/signal`: the two sources of the signal, each labelled. */
export interface AlignmentSignal {
  time: string;
  /** The shortest interval, milliseconds, the page should poll at. */
  minIntervalMs: number;
  degradation: string;
  spectrum: {
    state: AlignmentSpectrumState;
    /** Always `calculated`: the values come from the spectrum, not from the hardware. */
    provenance: string;
    device: string | null;
    measuredAt: string | null;
    snrDb: number | null;
    channelPowerDbfs: number | null;
    level: QualityLevelName | null;
  };
  decoder: {
    state: 'available' | 'unavailable';
    channelErrorRatePercent: AlignmentMetric;
    signalLevelDbfs: AlignmentMetric;
    /** Cumulative counter of the frame synchronizer: a count that grows between readings means it is synchronized. */
    framesSynchronized: AlignmentMetric;
    syncLosses: AlignmentMetric;
  };
}

/** The level of the quality indicator of the spectrum. */
export type QualityLevelName = 'none' | 'weak' | 'usable' | 'good';

/** One entry of the alignment log. */
export interface AlignmentEntry {
  id: number;
  recordedAt: string;
  device: string | null;
  satellite: string | null;
  azimuthDeg: number | null;
  elevationDeg: number | null;
  skewDeg: number | null;
  notes: string;
  spectrum: { provenance: string; snrDb: number; channelPowerDbfs: number; level: string } | null;
  decoder: { provenance: string; channelErrorRatePercent: number | null; signalLevelDbfs: number | null } | null;
  /**
   * The receiver gain the device reported as applied when the entry was recorded (task 260); `null`
   * when none was known (no device, not open, not configured, or recorded before). Absent from an older server.
   */
  gain?: SdrAppliedGain | null;
}

/** Body of `GET /api/v1/antenna/alignment/log`. */
export interface AlignmentLog {
  limit: number;
  /** Newest first. */
  entries: AlignmentEntry[];
}

/** Body of `POST /api/v1/antenna/alignment/log`: what the operator enters; the readings are the server's. */
export interface AlignmentEntryRequest {
  device?: string;
  satellite?: string;
  azimuthDeg?: number;
  elevationDeg?: number;
  skewDeg?: number;
  notes?: string;
}

/** The session of the alignment assistant, kept by the server so it resumes from another browser (task 115). */
export interface AlignmentAssistantSession {
  startedAt: string;
  updatedAt: string;
  /** The step the operator is on, 1 to 8. */
  step: number;
  /** The satellite profile chosen in the first step. */
  satellite: string | null;
  /** When the session was completed; `null` while it is open. */
  completedAt: string | null;
}

/** Body of `GET` and `PUT /api/v1/antenna/alignment/assistant`: the session, or `null` when there is none. */
export interface AlignmentAssistant {
  session: AlignmentAssistantSession | null;
}

/** Body of `PUT /api/v1/antenna/alignment/assistant`. */
export interface AlignmentAssistantRequest {
  step: number;
  satellite?: string | null;
  completed?: boolean;
}

/** Name of the binary channel that carries the spectrum frames (task 048). */
export const SPECTRUM_CHANNEL = 'spectrum.frames';

// ---- the reception history (task 170) ----------------------------------------------------------

/** Name of the channel that tells the Reception History a reception opened, was checkpointed or closed (task 170). */
export const RECEPTIONS_CHANNEL = 'receptions.history';

/** Why a reception ended; `null` in the record while it is in progress. */
export type ReceptionEndReason = 'stopped' | 'error' | 'interrupted';

/** The values the `end` filter takes: a reason, or a reception still running. */
export type ReceptionEndFilter = ReceptionEndReason | 'in_progress';

/** The summary of the signal indicator a pipeline measures over a reception. */
export interface ReceptionQuality {
  /** A stable identifier, such as `mer_db`. */
  readonly indicator: string;
  readonly samples: number;
  readonly min: number;
  readonly avg: number;
  readonly max: number;
}

/** The statistics of a reception, copied from the metrics: `null` is unavailable, never zero. */
export interface ReceptionStatistics {
  readonly packetsReceived: number | null;
  readonly packetsLost: number | null;
  readonly decodingErrors: number | null;
  readonly filesReconstructed: number | null;
  readonly imagesReceived: number | null;
  readonly sampleLoss: number | null;
  readonly bufferOverruns: number | null;
  readonly quality: ReceptionQuality | null;
}

/** One reception of the history. */
export interface Reception {
  readonly id: string;
  readonly instance: string;
  /** UTC. */
  readonly startedAt: string;
  /** UTC; `null` while in progress, and for an interrupted reception that never wrote a checkpoint. */
  readonly endedAt: string | null;
  /** `endedAt` is the last checkpoint of an interrupted reception, not a measured end. */
  readonly endedAtIsCheckpoint: boolean;
  readonly inProgress: boolean;
  readonly endReason: ReceptionEndReason | null;
  /** The code of the failure of an `error` end. */
  readonly endDetail: string | null;
  readonly lastCheckpointAt: string | null;
  readonly satellite: string | null;
  readonly satelliteVersion: number | null;
  readonly plugin: string;
  readonly pluginVersion: string | null;
  readonly pipeline: string;
  readonly pipelineVersion: string | null;
  readonly source: {
    readonly kind: 'device' | 'playback';
    /** An IQ file played back: not a live reception. */
    readonly playback: boolean;
    readonly id: string;
    readonly model: string | null;
    readonly serial: string | null;
  };
  readonly frequencyHz: number | null;
  readonly sampleRateHz: number | null;
  /** The predicted pass the pass gate started it for (task 303); absent or `null` otherwise. */
  readonly pass?: ReceptionPass | null;
  readonly statistics: ReceptionStatistics;
  readonly productCount: number;
}

/** The predicted pass of a gated reception: estimates from the orbital elements, not measurements. */
export interface ReceptionPass {
  readonly estimate: true;
  /** UTC; the predicted rise. */
  readonly aos: string;
  /** UTC; the predicted set. */
  readonly los: string;
  readonly maxElevationDeg: number;
}

/** `GET /api/v1/receptions`. */
export interface ReceptionList {
  readonly items: readonly Reception[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  /** The server's time (UTC): the reference of the duration of a reception in progress. */
  readonly now: string;
}

/** `GET /api/v1/receptions/{id}`. */
export interface ReceptionDetail {
  readonly reception: Reception;
  readonly now: string;
}

/** A receiver setting a reception records (task 262, ADR-029). */
export type ReceptionSetting = 'gain' | 'agc' | 'biasTee';

/**
 * One receiver setting change of a reception (`GET /api/v1/receptions/setting-changes`, task 262).
 * `previous` and `value` are in the form of the SDR status: `gain` as `settings.gain`, `agc` as
 * `{mode}`, `biasTee` a boolean; `previous` is `null` for the value in effect when the reception
 * opened. `actor` is `null` while the station has no sign-in.
 */
export interface ReceptionSettingChange {
  readonly reception: string;
  readonly seq: number;
  /** UTC, RFC 3339. */
  readonly changedAt: string;
  readonly setting: ReceptionSetting;
  readonly previous: unknown;
  readonly value: unknown;
  readonly actor: string | null;
}

/** `GET /api/v1/receptions/setting-changes`: one page, oldest first. */
export interface ReceptionSettingChanges {
  readonly items: readonly ReceptionSettingChange[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
  readonly from: string;
  readonly to: string;
}

/** The query of the setting changes: a range, optionally one reception. */
export interface ReceptionSettingChangesQuery {
  readonly from: string;
  readonly to: string;
  readonly reception?: string;
  readonly limit?: number;
}

/** `GET /api/v1/receptions/facets`. */
export interface ReceptionFacets {
  readonly satellites: readonly string[];
  readonly pipelines: readonly string[];
}

/** The query of the reception list; every filter is optional. */
export interface ReceptionQuery {
  readonly limit: number;
  readonly offset: number;
  readonly order?: 'asc' | 'desc';
  readonly satellite?: readonly string[];
  readonly pipeline?: readonly string[];
  readonly end?: readonly ReceptionEndFilter[];
  /** UTC instants, RFC 3339. */
  readonly from?: string;
  readonly to?: string;
}

/** A notice of `receptions.history`. */
export interface ReceptionsChanged {
  readonly event: 'opened' | 'checkpointed' | 'closed';
  readonly id: string;
}

/** One stored measurement of `GET /api/v1/quality/measurements` (task 226). */
export interface QualityMeasurement {
  name: string;
  /** The unit of the monitor measurement; `null` when the monitor no longer publishes the name. */
  unit: string | null;
  provenance: Provenance | null;
  /** Whether the monitor publishes the measurement now. */
  current: boolean;
  lastStoredAt: string;
}

/** Body of `GET /api/v1/quality/measurements`. */
export interface QualityMeasurements {
  /** `monitoring.qualityHistory.enabled`. */
  enabled: boolean;
  /** `monitoring.qualityHistory.keepDays`: the longest range of a series. */
  keepDays: number;
  measurements: QualityMeasurement[];
}

/** `[minuteStart (UTC), min, mean, max, last, samples, unavailable]`; a value without data is `null`, never 0. */
export type QualityPoint = readonly [string, number | null, number | null, number | null, number | null, number, number];

export interface QualitySeries {
  name: string;
  unit: string | null;
  points: QualityPoint[];
}

/** Body of `GET /api/v1/quality/series`. */
export interface QualitySeriesAnswer {
  /** Minutes of each point: 1 when the range has at most `maxPoints` minutes. */
  bucketMinutes: number;
  series: QualitySeries[];
}

/** Query of `GET /api/v1/quality/series`; times are RFC 3339 in UTC. */
export interface QualitySeriesQuery {
  names: readonly string[];
  from: string;
  to: string;
  maxPoints: number;
}

// ---- the orbital data of the antenna alignment (task 110) -------------------------------------

/** Formats of orbital elements a source or an upload carries. */
export type OrbitalFormat = 'tle' | 'omm-json';

/** What storing a set of elements did. */
export type OrbitalOutcome = 'inserted' | 'replaced' | 'refreshed' | 'keptNewer' | 'full';

/** The age of a set of elements against `warnAfterDays`. */
export type OrbitalAgeState = 'fresh' | 'warning';

/** A configured source of orbital elements. */
export interface OrbitalSource {
  id: string;
  name: string;
  /** May hold `{noradId}`, replaced by the catalog number of each satellite. */
  url: string;
  format: OrbitalFormat;
}

/** A set of elements the station stored, with its age. */
export interface OrbitalElements {
  noradId: number;
  name: string | null;
  /** `false` when the stored text no longer passes the checks: `problem` says why, the values are absent. */
  valid: boolean;
  problem: string | null;
  /** RFC 3339, UTC. */
  epoch: string | null;
  ageSeconds: number | null;
  ageState: OrbitalAgeState | null;
  warnAfterDays: number;
  format: OrbitalFormat;
  /** A configured source id, or `upload`. */
  source: string;
  fetchedAt: string;
  fetchedAgeSeconds: number;
  geosynchronous: boolean | null;
  inclinationDeg: number | null;
  eccentricity: number | null;
  meanMotionRevPerDay: number | null;
  /** The text as stored. */
  raw: string;
}

export interface OrbitalStoredItem {
  noradId: number;
  source: string;
  outcome: OrbitalOutcome;
}

export interface OrbitalRejectedItem {
  position: number;
  label: string | null;
  code: string;
  detail: string;
}

export interface OrbitalRefreshError {
  source: string;
  noradId: number | null;
  code: string;
  detail: string;
}

/** The World Magnetic Model of the station: `GET /api/v1/antenna/magnetic-model`. */
export interface MagneticModelState {
  /** `available` (used for the declination), `expired` (kept, past its validity: not used) or `missing`. */
  readonly state: 'available' | 'expired' | 'missing';
  readonly name: string | null;
  /** Decimal years. */
  readonly epoch: number | null;
  readonly validUntil: number | null;
  readonly release: string | null;
  /** When the kept file was written (UTC). */
  readonly updatedAt: string | null;
  /** Where an update downloads from. */
  readonly source: string;
  /** Whether this build can download. */
  readonly canUpdate: boolean;
}

/** The report of one refresh from the network. */
export interface OrbitalRefreshReport {
  trigger: 'manual' | 'scheduled';
  startedAt: string;
  finishedAt: string;
  requests: number;
  stored: OrbitalStoredItem[];
  ignored: number;
  errors: OrbitalRefreshError[];
  rejected: OrbitalRejectedItem[];
}

export interface OrbitalSatellite {
  id: string;
  name: string;
  kind: 'builtin' | 'operator';
  orbit: 'geostationary' | 'other';
  noradId: number | null;
  elements: OrbitalElements | null;
}

export interface OrbitalFetch {
  /** The `antenna.orbitalData.enabled` option. */
  enabled: boolean;
  /** Whether this build has an HTTP client. */
  available: boolean;
  refreshHours: number;
  warnAfterDays: number;
  sources: OrbitalSource[];
  running: boolean;
  lastRefresh: OrbitalRefreshReport | null;
}

/** `GET /api/v1/antenna/orbital`. */
export interface OrbitalOverview {
  fetch: OrbitalFetch;
  satellites: OrbitalSatellite[];
  /** Stored sets of satellites that are no longer tracked. */
  other: OrbitalElements[];
}

/** Body of `POST /api/v1/antenna/orbital/upload`. */
export interface OrbitalUploadRequest {
  format: OrbitalFormat;
  text: string;
}

/** Answer of the upload. */
export interface OrbitalUploadResult {
  stored: OrbitalStoredItem[];
  ignored: number;
  rejected: OrbitalRejectedItem[];
}

export interface OrbitalVector {
  xKm: number;
  yKm: number;
  zKm: number;
}

/** `GET /api/v1/antenna/orbital/{noradId}/position`: calculated from the elements (SGP4), approximate. */
export interface OrbitalPosition {
  noradId: number;
  name: string | null;
  /** The instant the position is for. */
  time: string;
  /** The epoch of the elements used. */
  epoch: string;
  /** Seconds from the epoch to `time`; negative before it. */
  offsetSeconds: number;
  ageState: OrbitalAgeState;
  warnAfterDays: number;
  source: string;
  fetchedAt: string;
  eci: OrbitalVector;
  eciVelocityKmS: OrbitalVector;
  ecef: OrbitalVector;
  latitudeDeg: number;
  longitudeDeg: number;
  altitudeKm: number;
}

// ---- the pointing indicators of the antenna alignment (task 113) ------------------------------

/** Where the position of the satellite comes from. */
export type PointingPositionSource = 'nominal' | 'orbital';

/** How the position is chosen: `auto` takes the nominal position of a geostationary satellite, else the orbital elements. */
export type PointingSourceChoice = 'auto' | 'nominal' | 'orbital';

/** Visibility of the satellite from the station against the horizon and the elevation mask. */
export type PointingVisibilityState = 'visible' | 'belowMask' | 'belowHorizon';

/** The state of the skew calculation. */
export type PointingSkewState = 'available' | 'notApplicable' | 'unavailable';

/** The polarization a satellite is stated to transmit with. */
export type PointingPolarization = 'vertical' | 'horizontal' | 'rightHandCircular' | 'leftHandCircular';

/** Why a satellite cannot be chosen from the place of the station. */
export type SatelliteRefusal = 'notTransmitting' | 'testingPasses' | 'belowHorizon' | 'onHorizon' | 'testingLargeDish' | 'testing';

/** `GET /api/v1/antenna/satellites`: the satellites from the registered place, the ones that can be received first. */
export interface SatelliteOfferAnswer {
  located: boolean;
  lowestElevationDeg: number;
  best: string | null;
  satellites: {
    id: string;
    name: string;
    elevationDeg: number | null;
    receivable: boolean;
    reason: SatelliteRefusal | null;
    needsClearHorizon: boolean;
  }[];
}

/** The orbital elements a pointing was calculated from. */
export interface PointingElements {
  noradId: number;
  /** RFC 3339, UTC. */
  epoch: string;
  ageSeconds: number;
  ageState: OrbitalAgeState;
  warnAfterDays: number;
  /** A configured source id, or `upload`. */
  source: string;
  fetchedAt: string;
}

export interface PointingSatellite {
  id: string;
  name: string;
  kind: 'builtin' | 'operator';
  orbit: 'geostationary' | 'other';
  noradId: number | null;
}

export interface PointingPosition {
  source: PointingPositionSource;
  /** The nominal longitude, east positive; only for a nominal position. */
  nominalLongitudeDeg: number | null;
  /** The elements used; only for an orbital position. */
  elements: PointingElements | null;
}

export interface PointingAzimuth {
  /** `false` when the satellite is at the zenith. */
  defined: boolean;
  trueDeg: number | null;
  /** Absent when no magnetic declination was entered. */
  magneticDeg: number | null;
}

export interface PointingDeclination {
  deg: number;
  source: string;
}

export interface PointingRefraction {
  enabled: boolean;
  model: string;
  deg: number;
}

export interface PointingElevation {
  geometricDeg: number;
  /** Only when the refraction correction is on. */
  apparentDeg: number | null;
  usedDeg: number;
  refraction: PointingRefraction;
}

export interface PointingVisibility {
  state: PointingVisibilityState;
  maskDeg: number;
  lowElevationWarning: boolean;
  lowElevationThresholdDeg: number;
}

export interface PointingSkew {
  state: PointingSkewState;
  /** Why the skew is not applicable or not available. */
  reason: string | null;
  /** In (-90, 90], positive counter-clockwise seen from behind the dish, looking at the satellite. */
  deg: number | null;
  polarization: PointingPolarization | null;
}

/** `GET /api/v1/antenna/pointing`: the angles to point the registered antenna at a satellite, calculated. */
export interface Pointing {
  satellite: PointingSatellite;
  /** RFC 3339, UTC: the instant the angles are for. */
  time: string;
  position: PointingPosition;
  azimuth: PointingAzimuth;
  magneticDeclination: PointingDeclination | null;
  rangeKm: number;
  elevation: PointingElevation;
  visibility: PointingVisibility;
  skew: PointingSkew;
  warnings: string[];
}

/** The query of the pointing request. */
export interface PointingQuery {
  /** A tracked satellite; the target saved on the Satellite page when absent. */
  satellite?: string;
  /** UTC, `YYYY-MM-DDTHH:MM:SSZ`; now when absent. */
  at?: string;
  source?: PointingSourceChoice;
}

/** The status of one satellite in a pass prediction (task 208). */
export type PassSatelliteStatus = 'predicted' | 'alwaysVisible' | 'neverVisible' | 'noElements' | 'failed';

/** One satellite of `GET /api/v1/antenna/passes`. */
export interface PassSatellite {
  id: string;
  name: string;
  kind: 'builtin' | 'operator';
  orbit: 'geostationary' | 'other';
  noradId: number | null;
  status: PassSatelliteStatus;
  /** Where its position came from; `null` without one. */
  positionSource: 'nominal' | 'orbital' | null;
  /** The elements used, with their age from now; `null` for a nominal or missing position. */
  elements: PointingElements | null;
  passCount: number;
  /** The elevation at the start of the window, for a geostationary satellite. */
  elevationDeg: number | null;
  /** Codes: `passes.elements_old`. */
  warnings: string[];
}

/** A satellite seen from the station at one instant of a pass. */
export interface PassPoint {
  /** RFC 3339, UTC. */
  time: string;
  /** True azimuth, degrees; `null` at the zenith. */
  azimuthDeg: number | null;
  elevationDeg: number;
  rangeKm: number;
  /** Negative while the satellite approaches. */
  rangeRateKmS: number;
  /** Doppler shift of the requested frequency, hertz; `null` without one. */
  dopplerHz: number | null;
}

/** One predicted pass. */
export interface Pass {
  satelliteId: string;
  rise: PassPoint;
  culmination: PassPoint;
  set: PassPoint;
  maxElevationDeg: number;
  durationSeconds: number;
  direction: 'northbound' | 'southbound';
  startsBeforeWindow: boolean;
  endsAfterWindow: boolean;
  /** The sky path, evenly spaced in time from rise to set. */
  path: PassPoint[];
}

/** `GET /api/v1/antenna/passes`: the passes of the tracked satellites over the station (task 208). Every value is an estimate. */
export interface PassPrediction {
  estimate: true;
  from: string;
  to: string;
  hours: number;
  minElevationDeg: number;
  horizonMask: { azimuthDeg: number; elevationDeg: number }[];
  refraction: boolean;
  frequencyHz: number | null;
  satellites: PassSatellite[];
  passes: Pass[];
  /** More passes were found than the answer holds. */
  truncated: boolean;
}

/** Query of `GET /api/v1/antenna/passes`. */
export interface PassQuery {
  /** Tracked satellites; every one when empty or absent. */
  satellites?: readonly string[];
  /** UTC, `YYYY-MM-DDTHH:MM:SSZ`; now when absent. */
  from?: string;
  /** 1 to 168; `antenna.pointing.passWindowHours` (48) when absent. */
  hours?: number;
  /** 0 to 90; the configured minimum when absent. */
  minElevation?: number;
  /** Frequency whose Doppler shift is given, hertz. */
  frequencyHz?: number;
}

/** Role of a user (`docs/security/authentication.md`); its permissions: `docs/security/authorization.md`. */
export type UserRole = 'viewer' | 'operator' | 'admin';

/** The signed-in user, as the server describes the session. Never carries a secret. */
export interface SessionUser {
  name: string;
  role: UserRole;
  /** An administrator set the password: the user must choose a new one before anything else (task 173). */
  mustChangePassword?: boolean | undefined;
}

/** The first-access flow (task 173): open while no enabled administrator exists. */
export interface SetupState {
  open: boolean;
  /** The request does not come from the station itself: the one-time setup code from the log is needed. */
  codeRequired: boolean;
}

/**
 * `GET /api/v1/auth/session` (public, always 200). `authenticationActive` is true once an enabled
 * administrator exists; `user` is `null` when the request carried no valid session.
 */
export interface AuthSession {
  authenticationActive: boolean;
  user: SessionUser | null;
  /**
   * Permission names of the request's subject (task 117): every one while authentication is not
   * active, none without a session, the role's otherwise. Convenience only: the server enforces.
   */
  permissions: string[];
  /** Present only while the first-access flow is open. */
  setup?: SetupState | undefined;
}

/** Body of `POST /api/v1/auth/setup` (task 173): creates the first administrator and signs it in. */
export interface SetupRequest {
  userName: string;
  password: string;
  /** The one-time code printed in the log at start-up; not needed from the station itself. */
  setupCode?: string | undefined;
}

/** Body of `POST /api/v1/auth/sign-in`. The password is sent once and never kept by the client. */
export interface SignInRequest {
  userName: string;
  password: string;
}

/** Answer of a successful sign-in; the session itself travels in an `HttpOnly` cookie. */
export interface SignedIn {
  user: SessionUser;
  /** Permission names of the user's role. */
  permissions: string[];
}

/** Body of `PUT /api/v1/auth/password`. */
export interface PasswordChangeRequest {
  currentPassword: string;
  newPassword: string;
}

/** A user as the administration lists it (task 173). Never carries a password or a hash. */
export interface UserSummary {
  id: number;
  name: string;
  role: UserRole;
  enabled: boolean;
  /** RFC 3339, UTC. */
  createdAt: string;
  lastSignInAt: string | null;
  mustChangePassword: boolean;
  /** Live sessions. */
  sessions: number;
}

/** `GET /api/v1/users`. */
export interface UserList {
  users: UserSummary[];
  /** The roles that can be assigned. */
  roles: UserRole[];
}

/** Body of `POST /api/v1/users`. */
export interface NewUserRequest {
  userName: string;
  role: UserRole;
  /** The password the user starts with; the administrator hands it over. */
  password: string;
  /** The user must choose their own password at the first sign-in (the server's default). */
  mustChangePassword: boolean;
}

/** A live session as the administration lists it. Never carries the token. */
export interface SessionSummary {
  id: number;
  userId: number;
  userName: string;
  createdAt: string;
  lastUsedAt: string;
  expiresAt: string;
  /** Address of the client at sign-in. */
  clientAddress: string;
  /** Summary of the user agent at sign-in (the device). */
  userAgent: string;
  /** The session of this very request. */
  current: boolean;
}

/** `GET /api/v1/sessions`. */
export interface SessionList {
  sessions: SessionSummary[];
}

/** Answer of a revocation of several sessions. */
export interface RevokedSessions {
  revoked: number;
}

// ---- the logs (task 156) -----------------------------------------------------------------------------

/** Name of the channel with the log entries as they are recorded, filtered for the client (task 156). */
export const LOGS_CHANNEL = 'logs.entries';

/** The levels of a log entry, the most severe first. */
export const LOG_LEVELS = ['error', 'warning', 'information', 'debug', 'trace'] as const;
export type LogLevel = (typeof LOG_LEVELS)[number];

/** The categories of a log entry. */
export const LOG_CATEGORIES = [
  'System',
  'SDR',
  'Acquisition',
  'Processing',
  'Decoder',
  'Satellite',
  'Pipeline',
  'Storage',
  'Image',
  'Network',
  'Security',
  'Frontend',
] as const;
export type LogCategory = (typeof LOG_CATEGORIES)[number];

/** One log entry; the fields are text, already redacted by the server. */
export interface LogEntry {
  readonly seq: number;
  /** UTC, RFC 3339. */
  readonly time: string;
  readonly level: LogLevel;
  readonly category: LogCategory;
  readonly message: string;
  readonly fields: Readonly<Record<string, string>>;
}

/** A page of `GET /api/v1/logs`, newest entry first. */
export interface LogsPage {
  readonly entries: readonly LogEntry[];
  /** Entries that matched; all of them when `complete`. */
  readonly total: number;
  /** `false` when the time budget ended the read before the oldest file. */
  readonly complete: boolean;
  /** Whether older entries follow this page. */
  readonly more: boolean;
  readonly offset: number;
  readonly limit: number;
  /** `files`, or `memory` when file output is off and only the recent entries are searched. */
  readonly source: 'files' | 'memory';
}

/** A message of `logs.entries`: the entries a client's filter selects, oldest first. */
export interface LogBatch {
  readonly entries: readonly LogEntry[];
  /** Entries the server could not carry between the last message and this one. */
  readonly skipped: number;
}

/** What the history and the stream are filtered by. Absent members select everything. */
export interface LogsFilter {
  readonly categories?: readonly LogCategory[] | undefined;
  /** The least severe level wanted. */
  readonly level?: LogLevel | undefined;
  /** Words that must all appear. */
  readonly text?: string | undefined;
}

/** The query of the history and the export; times are UTC with `Z`. */
export interface LogsQuery extends LogsFilter {
  readonly from?: string | undefined;
  readonly to?: string | undefined;
  readonly offset?: number | undefined;
  readonly limit?: number | undefined;
}

/** An error the interface reports to the server (`POST /api/v1/logs/frontend`). */
export interface FrontendReport {
  readonly level: 'error' | 'warning' | 'information';
  readonly message: string;
  readonly component?: string | undefined;
  readonly detail?: string | undefined;
  readonly url?: string | undefined;
}
