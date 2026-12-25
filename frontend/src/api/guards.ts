// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  MagneticModelState,
  PassPrediction,
  Pointing,
  SatelliteOfferAnswer,
  PointingElements,
  OrbitalAgeState,
  OrbitalElements,
  OrbitalFetch,
  OrbitalFormat,
  OrbitalOutcome,
  OrbitalOverview,
  OrbitalPosition,
  OrbitalRefreshError,
  OrbitalRefreshReport,
  OrbitalRejectedItem,
  OrbitalSatellite,
  OrbitalSource,
  OrbitalStoredItem,
  OrbitalUploadResult,
  OrbitalVector,
  AnimationCapabilities,
  AnimationExportCancelled,
  AnimationExportJob,
  AnimationLimitRange,
  AnimationLimits,
  CompositionCapabilities,
  CatalogChannel,
  CatalogKind,
  LocalizedText,
  LatestProduct,
  LatestProducts,
  ProductSeries,
  SeriesFrame,
  SeriesGap,
  ProductCatalog,
  ProductItem,
  HistoryEntry,
  CoverageRegion,
  ProductCoverage,
  ProductExports,
  ProductDetail,
  ProductHistory,
  ProductCalibration,
  ProductMetadata,
  ProductNavigation,
  ProductPixel,
  PixelLocation,
  DerivedSource,
  InheritedSources,
  SourcePixel,
  ProductStatus,
  SourceHeader,
  Facet,
  ProductFacets,
  QualityMeasurements,
  QualityPoint,
  QualitySeriesAnswer,
  ProductGroups,
  ProductList,
  ProductNeighbors,
  ProductsChanged,
  Reception,
  ReceptionDetail,
  ReceptionFacets,
  ReceptionSettingChange,
  ReceptionSettingChanges,
  ReceptionList,
  ReceptionsChanged,
  TilesManifest,
  AuthSession,
  SessionList,
  SessionSummary,
  SessionUser,
  RevokedSessions,
  UserList,
  UserSummary,
  SetupState,
  SignedIn,
  ApiErrorBody,
  ConfigDocument,
  ConfigChoiceSource,
  ConfigField,
  ConfigIssue,
  ConfigItem,
  ConfigItemKind,
  ConfigSaved,
  ConfigSchema,
  ConfigValidation,
  PipelineDetail,
  PipelineLastError,
  PipelineList,
  PipelineParameter,
  PipelineReason,
  PipelineStage,
  PipelineState,
  PipelineSummary,
  PipelineTransition,
  PlatformParameter,
  PlatformReport,
  PluginDetail,
  PluginLink,
  PluginList,
  PluginMetadata,
  PluginParameter,
  PluginParameterKind,
  PluginPipeline,
  PluginReason,
  PluginStage,
  PluginSummary,
  RestartCapability,
  SatelliteList,
  SatelliteProfile,
  SatelliteProfileView,
  SatelliteSelected,
  SatelliteSelectionView,
  SdrAvailability,
  SdrBiasTee,
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrRemoteTest,
  SdrDevice,
  SdrDeviceList,
  SdrDeviceSetting,
  SdrDevicesChanged,
  SdrDriverStatus,
  SdrGainModel,
  SdrGainStage,
  SdrReason,
  SdrRescan,
  AlignmentEntry,
  AlignmentAssistant,
  AlignmentLog,
  AlignmentMetric,
  AlignmentSignal,
  SdrAppliedGain,
  SdrDeviceStatus,
  SdrStatusChanged,
  SignalQualityInfo,
  SpectrumInfo,
  SdrValueSet,
  Verified,
  FieldProblem,
  Measurement,
  MonitorHistory,
  MonitorSnapshot,
  ServerMessage,
  StandardStateName,
  StateInfo,
  LogBatch,
  LogEntry,
  LogsPage,
  SystemInfo,
  SystemStatusData,
} from './types';
import { GROUP_KEYS, LOG_CATEGORIES, LOG_LEVELS, PROVENANCES, STANDARD_STATE_NAMES } from './types';

type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function isText(value: unknown): value is string {
  return typeof value === 'string';
}

function isTextOrNull(value: unknown): value is string | null {
  return value === null || typeof value === 'string';
}

function isCount(value: unknown): value is number {
  return typeof value === 'number' && Number.isInteger(value) && value >= 0;
}

function isFieldProblem(value: unknown): value is FieldProblem {
  return (
    isObject(value) && isText(value['field']) && isText(value['code']) && isText(value['message'])
  );
}

/** Whether a parsed body has the shape of an error response. */
export function isApiErrorBody(value: unknown): value is ApiErrorBody {
  if (!isObject(value) || !isObject(value['error'])) {
    return false;
  }
  const error = value['error'];
  const fields = error['fields'];
  return (
    isText(error['code']) &&
    isText(error['class']) &&
    isText(error['message']) &&
    isText(error['requestId']) &&
    (fields === undefined || (Array.isArray(fields) && fields.every(isFieldProblem)))
  );
}

/**
 * Whether a parsed body has the shape of `GET /api/v1/system/info`. Unknown extra fields are
 * accepted: within a major version the backend only adds fields.
 */
export function isSystemInfo(value: unknown): value is SystemInfo {
  if (!isObject(value)) {
    return false;
  }
  const { build, state, os } = value;
  if (!isObject(build) || !isObject(state) || !isObject(os)) {
    return false;
  }
  const reason = state['reason'];
  const reasonOk =
    reason === null || (isObject(reason) && isText(reason['code']) && isText(reason['message']));
  return (
    isText(value['name']) &&
    isText(value['version']) &&
    isCount(build['number']) &&
    isText(build['revision']) &&
    (build['kind'] === 'ci' || build['kind'] === 'local') &&
    isText(state['state']) &&
    (STANDARD_STATE_NAMES as readonly string[]).includes(state['state']) &&
    reasonOk &&
    isText(state['since']) &&
    isText(value['startTime']) &&
    isCount(value['uptimeSeconds']) &&
    isTextOrNull(os['name']) &&
    isTextOrNull(os['version']) &&
    isText(value['architecture']) &&
    isTextOrNull(value['hardwareModel'])
  );
}

function isStateInfo(value: unknown): value is StateInfo {
  if (!isObject(value)) {
    return false;
  }
  const reason = value['reason'];
  return (
    isText(value['state']) &&
    (STANDARD_STATE_NAMES as readonly string[]).includes(value['state']) &&
    (reason === null || (isObject(reason) && isText(reason['code']) && isText(reason['message']))) &&
    isText(value['since'])
  );
}

/** Whether a parsed value is the data of the `system.status` channel. */
export function isSystemStatusData(value: unknown): value is SystemStatusData {
  return isObject(value) && isStateInfo(value['state']) && isCount(value['uptimeSeconds']);
}

function isMeasurement(value: unknown): value is Measurement {
  if (!isObject(value)) {
    return false;
  }
  const { provenance, value: measured } = value;
  return (
    isText(value['name']) &&
    isText(value['unit']) &&
    isText(provenance) &&
    (PROVENANCES as readonly string[]).includes(provenance) &&
    // A value exists exactly when the measurement is not unavailable.
    (provenance === 'unavailable'
      ? measured === null
      : isText(measured) || (typeof measured === 'number' && Number.isFinite(measured))) &&
    isTextOrNull(value['sampledAt']) &&
    isThresholds(value['thresholds'])
  );
}

function isThresholds(value: unknown): value is Measurement['thresholds'] {
  return (
    value === null ||
    (isObject(value) &&
      typeof value['warning'] === 'number' &&
      Number.isFinite(value['warning']) &&
      typeof value['error'] === 'number' &&
      Number.isFinite(value['error']) &&
      value['error'] >= value['warning'])
  );
}

/** Whether a parsed value is a monitoring snapshot (REST body and `monitor.snapshot` data). */
export function isMonitorSnapshot(value: unknown): value is MonitorSnapshot {
  return (
    isObject(value) &&
    isCount(value['sequence']) &&
    isText(value['time']) &&
    isText(value['degradationLevel']) &&
    Array.isArray(value['measurements']) &&
    value['measurements'].every(isMeasurement)
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/monitor/history/{name}`. */
export function isMonitorHistory(value: unknown): value is MonitorHistory {
  return (
    isObject(value) &&
    isText(value['name']) &&
    isText(value['unit']) &&
    isCount(value['capacity']) &&
    Array.isArray(value['points']) &&
    value['points'].every(
      (point: unknown) =>
        isObject(point) &&
        isText(point['time']) &&
        (point['value'] === null || (typeof point['value'] === 'number' && Number.isFinite(point['value']))),
    )
  );
}

/**
 * Whether a parsed WebSocket text message has the shape of a server message. The data of an
 * `event` is not inspected here: each subscriber checks the data of its own channel. Unknown extra
 * fields are accepted.
 */
export function isServerMessage(value: unknown): value is ServerMessage {
  if (!isObject(value)) {
    return false;
  }
  switch (value['type']) {
    case 'subscribed':
    case 'unsubscribed':
      return (
        isText(value['id']) &&
        isText(value['channel']) &&
        (value['binaryId'] === undefined || isCount(value['binaryId']))
      );
    case 'event':
      return (
        isText(value['channel']) &&
        isCount(value['seq']) &&
        isText(value['time']) &&
        isCount(value['dropped']) &&
        'data' in value
      );
    case 'error':
      return (
        (value['id'] === null || isText(value['id'])) &&
        isApiErrorBody({ error: value['error'] })
      );
    default:
      return false;
  }
}

function isTextList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every(isText);
}

const CONFIG_KIND_TYPES = [
  'boolean',
  'integer',
  'path',
  'text',
  'enumeration',
  'ipAddress',
  'networkList',
  'hostNameList',
  'profileOverrides',
  'satelliteSelection',
  'satelliteFrequencyOverrides',
  'sdrDevices',
  'sdrPlaybackFiles',
  'sdrRemoteSources',
  'pipelineInstances',
  'retentionPolicies',
  'enhancementRules',
  'qualityHistory',
  'metricsHistory',
  'alertRules',
  'alertNoise',
  'alertChannels',
  'publicGallery',
  'watermark',
  'station',
  'antennaUnit',
  'pointing',
  'orbitalData',
];

function isNumberOrNull(value: unknown): value is number | null {
  return value === null || (typeof value === 'number' && Number.isFinite(value));
}

const CONFIG_ITEM_KINDS: readonly string[] = [
  'text',
  'identifier',
  'cidr',
  'hostName',
  'frequency',
  'parameterValue',
  'transmissionReference',
  'entry',
  'choice',
  'integer',
] satisfies ConfigItemKind[];

const CONFIG_CHOICE_SOURCES: readonly string[] = [
  'profileParameters',
  'satellitePipelines',
  'satelliteProfiles',
  'satelliteTransmissions',
] satisfies ConfigChoiceSource[];

function isConfigItem(value: unknown): value is ConfigItem {
  return (
    isObject(value) &&
    isText(value['kind']) &&
    CONFIG_ITEM_KINDS.includes(value['kind']) &&
    (value['choices'] === null || (isText(value['choices']) && CONFIG_CHOICE_SOURCES.includes(value['choices']))) &&
    isNumberOrNull(value['minimum']) &&
    isNumberOrNull(value['maximum']) &&
    isNumberOrNull(value['maxLength']) &&
    isTextOrNull(value['unit']) &&
    (value['values'] === undefined || isTextList(value['values'])) &&
    (value['options'] === undefined ||
      (Array.isArray(value['options']) &&
        value['options'].every(
          (option: unknown) => isObject(option) && isText(option['name']) && isConfigItem(option['item']),
        )))
  );
}

/** The `items` of a field: absent (metadata version 1), `null`, or the description of the items. */
function isConfigItems(value: unknown): boolean {
  return (
    value === undefined ||
    value === null ||
    (isObject(value) && (value['key'] === null || isConfigItem(value['key'])) && isConfigItem(value['value']))
  );
}

function isConfigField(value: unknown): value is ConfigField {
  if (!isObject(value) || !isObject(value['kind'])) {
    return false;
  }
  const kind = value['kind'];
  return (
    isText(value['key']) &&
    isText(kind['type']) &&
    CONFIG_KIND_TYPES.includes(kind['type']) &&
    (kind['type'] !== 'enumeration' || isTextList(kind['values'])) &&
    'default' in value &&
    isNumberOrNull(value['minimum']) &&
    isNumberOrNull(value['maximum']) &&
    isNumberOrNull(value['maxLength']) &&
    isNumberOrNull(value['maxItems']) &&
    isTextOrNull(value['unit']) &&
    isConfigItems(value['items']) &&
    typeof value['restartRequired'] === 'boolean' &&
    typeof value['affectsReception'] === 'boolean' &&
    isTextOrNull(value['environment']) &&
    isText(value['descriptionKey']) &&
    typeof value['secret'] === 'boolean'
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/config/schema`. */
export function isConfigSchema(value: unknown): value is ConfigSchema {
  return (
    isObject(value) &&
    isCount(value['schemaVersion']) &&
    (value['metadataVersion'] === undefined || isCount(value['metadataVersion'])) &&
    isTextList(value['sections']) &&
    Array.isArray(value['fields']) &&
    value['fields'].every(isConfigField)
  );
}

function isPlatformParameter(value: unknown): value is PlatformParameter {
  if (!isObject(value)) return false;
  const number = value['kind'] === 'number';
  const flag = value['kind'] === 'flag';
  const ofKind = (item: unknown) =>
    number ? typeof item === 'number' && Number.isFinite(item) : typeof item === 'boolean';
  return (
    isText(value['key']) &&
    (number || flag) &&
    isText(value['unit']) &&
    ofKind(value['value']) &&
    ofKind(value['profileValue']) &&
    isNumberOrNull(value['minimum']) &&
    isNumberOrNull(value['maximum']) &&
    typeof value['powerOfTwo'] === 'boolean' &&
    typeof value['overridden'] === 'boolean' &&
    typeof value['estimate'] === 'boolean'
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/system/platform` (the part the interface reads). */
export function isPlatformReport(value: unknown): value is PlatformReport {
  if (!isObject(value) || !isObject(value['profile'])) return false;
  const profile = value['profile'];
  return (
    isText(profile['id']) &&
    isText(profile['name']) &&
    Array.isArray(profile['parameters']) &&
    profile['parameters'].every(isPlatformParameter)
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/config`. */
export function isConfigDocument(value: unknown): value is ConfigDocument {
  return (
    isObject(value) &&
    isText(value['revision']) &&
    isTextList(value['restartPending']) &&
    isObject(value['settings'])
  );
}

function isConfigIssue(value: unknown): value is ConfigIssue {
  return (
    isObject(value) &&
    isText(value['path']) &&
    isText(value['code']) &&
    isObject(value['params']) &&
    (value['severity'] === 'error' || value['severity'] === 'warning')
  );
}

/** Whether a parsed body has the shape of `POST /api/v1/config/validate`. */
export function isConfigValidation(value: unknown): value is ConfigValidation {
  return (
    isObject(value) &&
    typeof value['valid'] === 'boolean' &&
    Array.isArray(value['issues']) &&
    value['issues'].every(isConfigIssue)
  );
}

/** Whether a parsed body has the shape of a saved section. */
export function isConfigSaved(value: unknown): value is ConfigSaved {
  return (
    isObject(value) &&
    isText(value['revision']) &&
    isTextList(value['changedSections']) &&
    isTextList(value['restartPending']) &&
    Array.isArray(value['warnings']) &&
    value['warnings'].every(isConfigIssue)
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/system/restart`. */
export function isRestartCapability(value: unknown): value is RestartCapability {
  return isObject(value) && typeof value['available'] === 'boolean';
}

/** Whether a parsed body is the answer to a restart request. */
export function isRestartAccepted(value: unknown): value is { restarting: boolean } {
  return isObject(value) && typeof value['restarting'] === 'boolean';
}

const SATELLITE_STATUSES = ['transmitting', 'standby', 'not-transmitting', 'decommissioned'];
const SELECTION_SOURCES = ['configured', 'suggested', 'none'];

function isVerified<T>(value: unknown, isValue: (item: unknown) => item is T): value is Verified<T> {
  return (
    isObject(value) &&
    isValue(value['value']) &&
    isText(value['source']) &&
    isText(value['verifiedOn'])
  );
}

function isFiniteNumber(value: unknown): value is number {
  return typeof value === 'number' && Number.isFinite(value);
}

function isSatelliteStatus(value: unknown): value is string {
  return isText(value) && SATELLITE_STATUSES.includes(value);
}

function isSatelliteOrbit(value: unknown): boolean {
  if (!isObject(value)) return false;
  if (value['type'] === 'geostationary') return isVerified(value['longitudeDegrees'], isFiniteNumber);
  if (value['type'] === 'other') return isVerified(value['orbitalDataReference'], isText);
  return false;
}

function isSatelliteTransmission(value: unknown): boolean {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['plugin']) &&
    isVerified(value['frequencyHz'], isFiniteNumber) &&
    isText(value['polarization']) &&
    isTextOrNull(value['symbolRateReference'])
  );
}

/** Whether a parsed value is a satellite profile (`Profile` of `swr-satellite`). */
export function isSatelliteProfile(value: unknown): value is SatelliteProfile {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    isText(value['operator']) &&
    isCount(value['profileVersion']) &&
    typeof value['synthetic'] === 'boolean' &&
    isSatelliteOrbit(value['orbit']) &&
    isVerified(value['status'], isSatelliteStatus) &&
    Array.isArray(value['transmissions']) &&
    value['transmissions'].every(isSatelliteTransmission) &&
    (value['noradId'] === undefined || isVerified(value['noradId'], isFiniteNumber)) &&
    (value['pointingNotes'] === undefined || typeof value['pointingNotes'] === 'string')
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/satellites/{id}`. */
export function isSatelliteProfileView(value: unknown): value is SatelliteProfileView {
  return (
    isObject(value) &&
    isSatelliteProfile(value['profile']) &&
    Array.isArray(value['effectiveTransmissions']) &&
    value['effectiveTransmissions'].every(
      (item) =>
        isObject(item) &&
        isText(item['id']) &&
        isFiniteNumber(item['frequencyHz']) &&
        isFiniteNumber(item['profileFrequencyHz']) &&
        typeof item['overridden'] === 'boolean',
    ) &&
    typeof value['suggested'] === 'boolean' &&
    isTextList(value['selectedBy'])
  );
}

function isSelectionView(value: unknown): value is SatelliteSelectionView {
  return (
    isObject(value) &&
    isText(value['pipelineId']) &&
    isTextOrNull(value['profileId']) &&
    isText(value['source']) &&
    SELECTION_SOURCES.includes(value['source']) &&
    (value['status'] === null || isSatelliteStatus(value['status'])) &&
    isTextOrNull(value['staleProfileId'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/satellites`. */
export function isSatelliteList(value: unknown): value is SatelliteList {
  return (
    isObject(value) &&
    isText(value['revision']) &&
    Array.isArray(value['profiles']) &&
    value['profiles'].every(isSatelliteProfileView) &&
    Array.isArray(value['skipped']) &&
    value['skipped'].every((item) => isObject(item) && isText(item['origin']) && isTextList(item['reasons'])) &&
    Array.isArray(value['ignoredOverrides']) &&
    value['ignoredOverrides'].every((item) => isObject(item) && isText(item['key']) && isText(item['reason'])) &&
    Array.isArray(value['selections']) &&
    value['selections'].every(isSelectionView) &&
    isTextOrNull(value['suggestion'])
  );
}

/** Whether a parsed body has the shape of the answer to a selection. */
export function isSatelliteSelected(value: unknown): value is SatelliteSelected {
  return (
    isObject(value) &&
    isText(value['revision']) &&
    isSelectionView(value['selection']) &&
    isSatelliteStatus(value['status']) &&
    typeof value['notTransmitting'] === 'boolean' &&
    Array.isArray(value['warnings']) &&
    value['warnings'].every(isConfigIssue)
  );
}

const PLUGIN_STATES = ['available', 'running', 'error', 'unsupported'];

function isPluginReason(value: unknown): value is PluginReason {
  return isObject(value) && isText(value['code']) && isText(value['field']) && isText(value['message']);
}

function isPluginSummary(value: unknown): value is PluginSummary {
  return (
    isObject(value) &&
    isCount(value['position']) &&
    isTextOrNull(value['id']) &&
    isTextOrNull(value['name']) &&
    isTextOrNull(value['protocol']) &&
    isTextOrNull(value['version']) &&
    typeof value['state'] === 'string' &&
    PLUGIN_STATES.includes(value['state']) &&
    Array.isArray(value['reasons']) &&
    value['reasons'].every(isPluginReason)
  );
}

const PRODUCT_STATUSES: readonly string[] = ['complete', 'incomplete', 'in_progress', 'unknown', 'reduced'];

function isProductItem(value: unknown): value is ProductItem {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isTextOrNull(value['satellite']) &&
    isTextOrNull(value['channel']) &&
    isTextOrNull(value['region']) &&
    isText(value['productType']) &&
    isTextOrNull(value['format']) &&
    typeof value['status'] === 'string' &&
    PRODUCT_STATUSES.includes(value['status']) &&
    (value['media'] === 'image' || value['media'] === 'other') &&
    isText(value['time']) &&
    typeof value['timeFromReception'] === 'boolean' &&
    isNumberOrNull(value['widthPx']) &&
    isNumberOrNull(value['heightPx']) &&
    isNumberOrNull(value['bitDepth']) &&
    isTextOrNull(value['reception']) &&
    (value['relayedVia'] === undefined || isText(value['relayedVia'])) &&
    (value['derivedFrom'] === undefined || isText(value['derivedFrom'])) &&
    (value['rule'] === undefined || isText(value['rule'])) &&
    (value['title'] === undefined || isText(value['title'])) &&
    isFiniteNumber(value['sizeBytes']) &&
    isText(value['indexedAt']) &&
    (value['completeness'] === undefined || isCompleteness(value['completeness']))
  );
}

function isCompleteness(value: unknown): boolean {
  return isObject(value) && isCountOrNull(value['segmentsReceived']) && isCountOrNull(value['segmentsExpected']);
}

function isCoverageRegion(value: unknown): value is CoverageRegion {
  return (
    isObject(value) &&
    isCount(value['x']) &&
    isCount(value['y']) &&
    isCount(value['width']) &&
    isCount(value['height']) &&
    (value['kind'] === 'missing' || value['kind'] === 'recovered-fill')
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/coverage`. */
export function isProductCoverage(value: unknown): value is ProductCoverage {
  return (
    isObject(value) &&
    isText(value['id']) &&
    typeof value['status'] === 'string' &&
    PRODUCT_STATUSES.includes(value['status']) &&
    typeof value['known'] === 'boolean' &&
    isCountOrNull(value['segmentsExpected']) &&
    isCountOrNull(value['segmentsReceived']) &&
    Array.isArray(value['missingSegments']) &&
    value['missingSegments'].every(isCount) &&
    Array.isArray(value['missingRegions']) &&
    value['missingRegions'].every(isCoverageRegion) &&
    typeof value['regionsComplete'] === 'boolean' &&
    isCountOrNull(value['missingLines']) &&
    isCountOrNull(value['filledLines']) &&
    isCountOrNull(value['widthPx']) &&
    isCountOrNull(value['heightPx']) &&
    isTextOrNull(value['closedBy']) &&
    isTextOrNull(value['reason'])
  );
}

/** The parents of a composition or of a composite: absent, or a list of `{role, id}` or `{slot, id}`. */
function isParentRefs(value: unknown): boolean {
  return (
    value === undefined ||
    (Array.isArray(value) &&
      value.every(
        (entry) =>
          isObject(entry) &&
          (entry['role'] === undefined || entry['role'] === 'red' || entry['role'] === 'green' || entry['role'] === 'blue') &&
          (entry['slot'] === undefined || (isText(entry['slot']) && entry['slot'] !== '')) &&
          (entry['role'] !== undefined || entry['slot'] !== undefined) &&
          isText(entry['id']),
      ))
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}`. */
export function isProductDetail(value: unknown): value is ProductDetail {
  return (
    isProductItem(value) &&
    isParentRefs((value as unknown as Record<string, unknown>)['derivedFromAll']) &&
    isText((value as unknown as Record<string, unknown>)['checksum']) &&
    isText((value as unknown as Record<string, unknown>)['checksumAlgorithm']) &&
    isText((value as unknown as Record<string, unknown>)['plugin']) &&
    isProductReduction((value as unknown as Record<string, unknown>)['reduction'])
  );
}

/** The `reduction` of a product detail: absent, or the parameters and what was replaced (task 224). */
function isProductReduction(value: unknown): boolean {
  if (value === undefined) return true;
  if (!isObject(value) || !isObject(value['previous'])) return false;
  const previous = value['previous'];
  return (
    isCount(value['scaleDivisor']) &&
    (value['encoding'] === 'jpeg' || value['encoding'] === 'webpLossless') &&
    (value['quality'] === undefined || isCount(value['quality'])) &&
    typeof value['toneMapped'] === 'boolean' &&
    isCount(value['widthPx']) &&
    isCount(value['heightPx']) &&
    isText(value['format']) &&
    isText(value['at']) &&
    isCount(previous['sizeBytes']) &&
    isCount(previous['widthPx']) &&
    isCount(previous['heightPx']) &&
    isText(previous['checksum']) &&
    isText(previous['status']) &&
    isText(previous['format']) &&
    (previous['bitDepth'] === undefined || isCount(previous['bitDepth']))
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products`. */
export function isProductList(value: unknown): value is ProductList {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isProductItem) &&
    isFiniteNumber(value['total']) &&
    isFiniteNumber(value['offset']) &&
    isFiniteNumber(value['limit']) &&
    isTextOrNull(value['nextCursor']) &&
    (value['groups'] === undefined || isProductGroups(value['groups']))
  );
}

function isProductGroups(value: unknown): value is ProductGroups {
  return (
    isObject(value) &&
    typeof value['by'] === 'string' &&
    (GROUP_KEYS as readonly string[]).includes(value['by']) &&
    typeof value['truncated'] === 'boolean' &&
    Array.isArray(value['items']) &&
    value['items'].every((group) => isObject(group) && isTextOrNull(group['value']) && isCount(group['count']))
  );
}

function isFacet(value: unknown): value is Facet {
  return (
    isObject(value) &&
    typeof value['truncated'] === 'boolean' &&
    Array.isArray(value['values']) &&
    value['values'].every((entry) => isObject(entry) && isText(entry['value']) && isCount(entry['count']))
  );
}

function isLocalized(value: unknown): value is LocalizedText {
  return isObject(value) && isText(value['en']) && isText(value['pt-BR']);
}

function isCatalogKind(value: unknown): value is CatalogKind {
  if (!isObject(value) || !isText(value['id']) || !isCount(value['count']) || !isTextOrNull(value['latest'])) return false;
  if (value['described'] === false) return true;
  return (
    value['described'] === true &&
    isLocalized(value['name']) &&
    isLocalized(value['description']) &&
    Array.isArray(value['virtualChannels']) &&
    value['virtualChannels'].every(isCount) &&
    (value['nominalRepeatMinutes'] === null || isCount(value['nominalRepeatMinutes'])) &&
    isText(value['source']) &&
    isText(value['verifiedOn'])
  );
}

function isCatalogChannel(value: unknown): value is CatalogChannel {
  if (!isObject(value) || !isText(value['id']) || !isCount(value['count']) || !isTextOrNull(value['latest'])) return false;
  if (typeof value['carriedByActiveTransmission'] !== 'boolean') return false;
  if (value['described'] === false) return true;
  return (
    value['described'] === true &&
    isText(value['instrument']) &&
    isCount(value['number']) &&
    typeof value['wavelengthMicrometers'] === 'number' &&
    isText(value['category']) &&
    isLocalized(value['shortName']) &&
    isLocalized(value['shows']) &&
    isLocalized(value['uses']) &&
    isTextList(value['transmissions']) &&
    isText(value['source']) &&
    isText(value['verifiedOn'])
  );
}

function isLatestProduct(value: unknown): value is LatestProduct {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isTextOrNull(value['satellite']) &&
    isText(value['productType']) &&
    isTextOrNull(value['channel']) &&
    isTextOrNull(value['region']) &&
    isText(value['time']) &&
    isProductStatusName(value['status']) &&
    isCountOrNull(value['width']) &&
    isCountOrNull(value['height']) &&
    (value['rule'] === undefined || isText(value['rule'])) &&
    (value['title'] === undefined || isText(value['title']))
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/latest`. */
export function isLatestProducts(value: unknown): value is LatestProducts {
  return (
    isObject(value) &&
    isText(value['satellite']) &&
    Array.isArray(value['items']) &&
    value['items'].every(isLatestProduct)
  );
}

function isSeriesFrame(value: unknown): value is SeriesFrame {
  return isObject(value) && isText(value['id']) && isText(value['time']) && isProductStatusName(value['status']);
}

function isSeriesGap(value: unknown): value is SeriesGap {
  return (
    isObject(value) &&
    isText(value['from']) &&
    isText(value['to']) &&
    isCount(value['missingFrames'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/series`. */
export function isProductSeries(value: unknown): value is ProductSeries {
  return (
    isObject(value) &&
    Array.isArray(value['frames']) &&
    value['frames'].every(isSeriesFrame) &&
    Array.isArray(value['gaps']) &&
    value['gaps'].every(isSeriesGap) &&
    typeof value['truncated'] === 'boolean'
  );
}

function isLimitRange(value: unknown): value is AnimationLimitRange {
  return isObject(value) && isCount(value['min']) && isCount(value['max']) && value['min'] <= value['max'];
}

function isAnimationLimits(value: unknown): value is AnimationLimits {
  return (
    isObject(value) &&
    isLimitRange(value['fps']) &&
    isLimitRange(value['maxSide']) &&
    isLimitRange(value['dwellLastMs']) &&
    isCount(value['defaultFps']) &&
    isCount(value['defaultMaxSide']) &&
    isCount(value['defaultDwellLastMs']) &&
    isCount(value['maxFrames']) &&
    isCount(value['maxExportBytes'])
  );
}

function isCompositionCapabilities(value: unknown): value is CompositionCapabilities {
  return (
    isObject(value) &&
    Array.isArray(value['layouts']) &&
    value['layouts'].every((layout) => isObject(layout) && isText(layout['id']) && isCount(layout['panels'])) &&
    Array.isArray(value['transitionStyles']) &&
    value['transitionStyles'].every(isText) &&
    Array.isArray(value['sheetFormats']) &&
    value['sheetFormats'].every(isText) &&
    isCount(value['maxPanels']) &&
    isLimitRange(value['holdMs']) &&
    isLimitRange(value['transitionMs']) &&
    isCount(value['defaultHoldMs']) &&
    isCount(value['defaultTransitionMs']) &&
    isLimitRange(value['maxSide']) &&
    isCount(value['maxOutputFrames']) &&
    isCount(value['toleranceSeconds'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/animations/capabilities`. */
export function isAnimationCapabilities(value: unknown): value is AnimationCapabilities {
  if (!isObject(value) || typeof value['gif'] !== 'boolean') return false;
  const mp4 = value['mp4'];
  return (
    isObject(mp4) &&
    (mp4['state'] === 'available' || mp4['state'] === 'unsupported') &&
    isTextOrNull(mp4['reason']) &&
    isTextOrNull(mp4['encoder']) &&
    isAnimationLimits(value['limits']) &&
    isCompositionCapabilities(value['composition'])
  );
}

/** Whether a parsed body, or a message of `animation.export`, has the shape of an export job. */
export function isAnimationExportJob(value: unknown): value is AnimationExportJob {
  if (!isObject(value)) return false;
  const error = value['error'];
  return (
    isText(value['id']) &&
    (value['state'] === 'queued' ||
      value['state'] === 'running' ||
      value['state'] === 'done' ||
      value['state'] === 'failed' ||
      value['state'] === 'cancelled') &&
    (value['format'] === 'gif' || value['format'] === 'mp4' || value['format'] === 'png' || value['format'] === 'jpeg') &&
    isCount(value['framesDone']) &&
    isCount(value['framesTotal']) &&
    isCount(value['framesSkipped']) &&
    isTextOrNull(value['productId']) &&
    (error === null || (isObject(error) && isText(error['code']) && isText(error['message']))) &&
    isText(value['queuedAt']) &&
    // The second output of task 395: older answers have neither member.
    (value['marked'] === undefined ||
      value['marked'] === 'notAsked' ||
      value['marked'] === 'encoding' ||
      value['marked'] === 'made' ||
      value['marked'] === 'failed') &&
    (value['markedError'] === undefined || isTextOrNull(value['markedError']))
  );
}

/** Whether a parsed body has the shape of the answer of `DELETE /api/v1/animations/exports/{id}`. */
export function isAnimationExportCancelled(value: unknown): value is AnimationExportCancelled {
  return (
    isObject(value) &&
    (value['outcome'] === 'cancelled' || value['outcome'] === 'requested' || value['outcome'] === 'finished') &&
    isAnimationExportJob(value['job'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/catalog`. */
export function isProductCatalog(value: unknown): value is ProductCatalog {
  return (
    isObject(value) &&
    Array.isArray(value['satellites']) &&
    value['satellites'].every(
      (s) =>
        isObject(s) &&
        isText(s['id']) &&
        isText(s['name']) &&
        isTextOrNull(s['activeTransmission']) &&
        Array.isArray(s['productKinds']) &&
        s['productKinds'].every(isCatalogKind) &&
        Array.isArray(s['channels']) &&
        s['channels'].every(isCatalogChannel),
    )
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/facets`. */
export function isProductFacets(value: unknown): value is ProductFacets {
  return (
    isObject(value) &&
    ['satellite', 'channel', 'region', 'type', 'format', 'status'].every((key) => isFacet(value[key])) &&
    (value['rule'] === undefined || isFacet(value['rule'])) &&
    isTextOrNull(value['earliest']) &&
    isTextOrNull(value['latest'])
  );
}

function isPositiveCount(value: unknown): value is number {
  return isCount(value) && value > 0;
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/tiles`. */
export function isTilesManifest(value: unknown): value is TilesManifest {
  return (
    isObject(value) &&
    value['format'] === 'swr-tiles/1' &&
    isPositiveCount(value['width']) &&
    isPositiveCount(value['height']) &&
    isPositiveCount(value['tileSize']) &&
    isPositiveCount(value['levels']) &&
    (value['encoding'] === 'jpeg' || value['encoding'] === 'png') &&
    isCount(value['quality']) &&
    isText(value['sourceChecksum'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/neighbors`. */
export function isProductNeighbors(value: unknown): value is ProductNeighbors {
  return (
    isObject(value) &&
    (value['previous'] === null || isText(value['previous'])) &&
    (value['next'] === null || isText(value['next'])) &&
    isPositiveCount(value['position']) &&
    isPositiveCount(value['total'])
  );
}

function isProductStatusName(value: unknown): value is ProductStatus {
  return PRODUCT_STATUSES.includes(value as string);
}

function isCountOrNull(value: unknown): value is number | null {
  return value === null || isCount(value);
}

function isSourceHeader(value: unknown): value is SourceHeader {
  return (
    isObject(value) &&
    isText(value['name']) &&
    isText(value['value']) &&
    typeof value['truncated'] === 'boolean' &&
    typeof value['replaced'] === 'boolean'
  );
}

const CALIBRATION_QUANTITIES: readonly unknown[] = ['brightness_temperature', 'reflectance_factor', 'other'];
/** The most counts a table can have: ten bits (task 244). */
const MAX_CALIBRATION_ENTRIES = 1024;

/** Whether a value has the shape of the calibration of `GET /api/v1/products/{id}/metadata` (task 244). */
export function isProductCalibration(value: unknown): value is ProductCalibration {
  if (!isObject(value)) return false;
  const values = value['values'];
  const bits = value['bitsPerPixel'];
  return (
    CALIBRATION_QUANTITIES.includes(value['quantity']) &&
    isText(value['name']) &&
    isText(value['unit']) &&
    isCount(bits) &&
    bits >= 1 &&
    bits <= 10 &&
    (value['direction'] === 'increasing' || value['direction'] === 'decreasing') &&
    isFiniteNumber(value['minValue']) &&
    isFiniteNumber(value['maxValue']) &&
    (value['fillCount'] === null || isCount(value['fillCount'])) &&
    Array.isArray(values) &&
    values.length === 2 ** bits &&
    values.length <= MAX_CALIBRATION_ENTRIES &&
    values.every((entry: unknown) => entry === null || isFiniteNumber(entry))
  );
}

/** Whether a value has the shape of the navigation of `GET /api/v1/products/{id}/metadata` (task 245). */
export function isProductNavigation(value: unknown): value is ProductNavigation {
  if (!isObject(value)) return false;
  const numbers = [
    'subSatelliteLongitude',
    'columnOriginRad',
    'columnStepRad',
    'lineOriginRad',
    'lineStepRad',
    'semiMajorAxisM',
    'semiMinorAxisM',
    'perspectivePointHeightM',
  ];
  return (
    isText(value['projection']) &&
    (value['sweepAxis'] === 'x' || value['sweepAxis'] === 'y') &&
    (value['source'] === 'fixed_grid' || value['source'] === 'navigation_record') &&
    numbers.every((key) => isFiniteNumber(value[key]))
  );
}

/** Whether a value has the shape of the location of a pixel (task 245). */
export function isPixelLocation(value: unknown): value is PixelLocation {
  if (!isObject(value)) return false;
  if (value['onDisk'] === false) return value['latitude'] === undefined && value['longitude'] === undefined;
  const latitude = value['latitude'];
  const longitude = value['longitude'];
  const sun = value['sunElevation'];
  return (
    value['onDisk'] === true &&
    isFiniteNumber(latitude) &&
    Math.abs(latitude) <= 90 &&
    isFiniteNumber(longitude) &&
    Math.abs(longitude) <= 180 &&
    (sun === undefined || (isFiniteNumber(sun) && Math.abs(sun) <= 90))
  );
}

/** Whether a value has the shape of a source of a derived version (task 292). */
function isDerivedSource(value: unknown): value is DerivedSource {
  return isObject(value) && isText(value['id']) && isText(value['role']) && isTextOrNull(value['channel']);
}

/** Whether a value has the shape of the source pixel of a derived version (task 292). */
function isSourcePixel(value: unknown): value is SourcePixel {
  return (
    isObject(value) &&
    isCount(value['x']) &&
    isCount(value['y']) &&
    isCount(value['count']) &&
    value['count'] <= 255 &&
    typeof value['received'] === 'boolean' &&
    isDerivedSource(value)
  );
}

/** Whether a value has the shape of what a derived image inherits (task 292). */
export function isInheritedSources(value: unknown): value is InheritedSources {
  if (!isObject(value)) return false;
  const values = value['valuesFrom'];
  return (
    (value['navigationFrom'] === undefined || isDerivedSource(value['navigationFrom'])) &&
    (value['navigationReason'] === undefined || isText(value['navigationReason'])) &&
    (values === undefined || (isObject(values) && isProductCalibration(values['calibration']) && isDerivedSource(values))) &&
    (value['valuesReason'] === undefined || isText(value['valuesReason']))
  );
}

/** Whether a value is a channel sample of a colour pixel: a whole number from 0 to 255. */
function isSample(value: unknown): value is number {
  return isCount(value) && value <= 255;
}

/**
 * Whether a parsed body has the shape of `GET /api/v1/products/{id}/pixel`: for a grayscale image the count
 * (0 to 255); for a colour version (task 251) `channels` and `color` and no count.
 */
export function isProductPixel(value: unknown): value is ProductPixel {
  if (
    !isObject(value) ||
    !isText(value['id']) ||
    !isCount(value['x']) ||
    !isCount(value['y']) ||
    typeof value['received'] !== 'boolean' ||
    (value['location'] !== undefined && !isPixelLocation(value['location'])) ||
    (value['source'] !== undefined && !isSourcePixel(value['source']))
  ) {
    return false;
  }
  if ('color' in value || 'channels' in value) {
    const channels = value['channels'];
    const color = value['color'];
    return (
      value['count'] === undefined &&
      (channels === 3 || channels === 4) &&
      Array.isArray(color) &&
      color.length === channels &&
      color.every(isSample)
    );
  }
  return isCount(value['count']) && value['count'] <= 255;
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/metadata`. */
export function isProductMetadata(value: unknown): value is ProductMetadata {
  if (!isObject(value)) return false;
  const product = value['product'];
  const file = value['file'];
  const reception = value['reception'];
  return (
    isText(value['id']) &&
    isObject(product) &&
    isTextOrNull(product['satellite']) &&
    isTextOrNull(product['channel']) &&
    isTextOrNull(product['region']) &&
    isText(product['productType']) &&
    isTextOrNull(product['format']) &&
    isProductStatusName(product['status']) &&
    isText(product['time']) &&
    typeof product['timeFromReception'] === 'boolean' &&
    isCountOrNull(product['widthPx']) &&
    isCountOrNull(product['heightPx']) &&
    isCountOrNull(product['bitDepth']) &&
    isObject(file) &&
    isTextOrNull(file['format']) &&
    isCount(file['sizeBytes']) &&
    isText(file['checksum']) &&
    isText(file['checksumAlgorithm']) &&
    isTextOrNull(file['path']) &&
    isText(file['storedAt']) &&
    isObject(reception) &&
    isTextOrNull(reception['reception']) &&
    isProductStatusName(reception['status']) &&
    isText(reception['plugin']) &&
    Array.isArray(value['sourceHeaders']) &&
    value['sourceHeaders'].every(isSourceHeader) &&
    Array.isArray(value['derivedVersions']) &&
    value['derivedVersions'].every(
      (item: unknown) =>
        isObject(item) && isText(item['id']) && isText(item['kind']) && isCount(item['sizeBytes']) && isText(item['createdAt']),
    ) &&
    (value['calibration'] === undefined || value['calibration'] === null || isProductCalibration(value['calibration'])) &&
    (value['navigation'] === undefined || value['navigation'] === null || isProductNavigation(value['navigation'])) &&
    (value['inherited'] === undefined || isInheritedSources(value['inherited']))
  );
}

function isHistoryEntry(value: unknown): value is HistoryEntry {
  return (
    isObject(value) && isPositiveCount(value['seq']) && isText(value['time']) && isText(value['type']) && isObject(value['detail'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/history`. */
export function isProductHistory(value: unknown): value is ProductHistory {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isHistoryEntry) &&
    isCount(value['total']) &&
    isCount(value['offset']) &&
    isPositiveCount(value['limit'])
  );
}

function isNumberOrNullValue(value: unknown): value is number | null {
  return value === null || isCount(value);
}

function isDerivedExport(value: unknown): boolean {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['kind']) &&
    isTextOrNull(value['format']) &&
    isNumberOrNullValue(value['widthPx']) &&
    isNumberOrNullValue(value['heightPx']) &&
    isCount(value['sizeBytes']) &&
    isText(value['createdAt']) &&
    isText(value['fileName']) &&
    isTextOrNull(value['checksum']) &&
    isTextOrNull(value['checksumAlgorithm']) &&
    typeof value['available'] === 'boolean'
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/products/{id}/exports`. */
export function isProductExports(value: unknown): value is ProductExports {
  if (!isObject(value) || !isObject(value['original']) || !Array.isArray(value['derived'])) return false;
  const original = value['original'];
  return (
    isText(original['fileName']) &&
    isTextOrNull(original['format']) &&
    isCount(original['sizeBytes']) &&
    isText(original['checksum']) &&
    isText(original['checksumAlgorithm']) &&
    isText(original['status']) &&
    typeof original['incomplete'] === 'boolean' &&
    typeof original['available'] === 'boolean' &&
    value['derived'].every(isDerivedExport)
  );
}

/** Whether a message of `products.indexed` has the documented shape. */
export function isProductsChanged(value: unknown): value is ProductsChanged {
  return (
    isObject(value) &&
    (value['event'] === 'indexed' ||
      value['event'] === 'updated' ||
      value['event'] === 'removed' ||
      value['event'] === 'reindexed') &&
    isTextOrNull(value['id'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/plugins`. */
export function isPluginList(value: unknown): value is PluginList {
  return (
    isObject(value) && isText(value['contract']) && Array.isArray(value['plugins']) && value['plugins'].every(isPluginSummary)
  );
}

function isParameterKind(value: unknown): value is PluginParameterKind {
  if (!isObject(value)) return false;
  switch (value['type']) {
    case 'integer':
      return isFiniteNumber(value['min']) && isFiniteNumber(value['max']) && isFiniteNumber(value['step']);
    case 'float':
      return isFiniteNumber(value['min']) && isFiniteNumber(value['max']);
    case 'boolean':
      return true;
    case 'enumeration':
      return isTextList(value['choices']);
    case 'text':
      return isCount(value['maxLen']);
    default:
      return false;
  }
}

function isPluginParameter(value: unknown): value is PluginParameter {
  if (!isObject(value)) return false;
  const fallback = value['default'];
  return (
    isText(value['key']) &&
    isParameterKind(value['kind']) &&
    isTextOrNull(value['unit']) &&
    (typeof fallback === 'boolean' || isFiniteNumber(fallback) || isText(fallback)) &&
    isText(value['descriptionKey']) &&
    typeof value['live'] === 'boolean'
  );
}

function isPluginPorts(value: unknown): boolean {
  return Array.isArray(value) && value.every((port) => isObject(port) && isText(port['name']) && isText(port['kind']));
}

function isPluginStage(value: unknown): value is PluginStage {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['kind']) &&
    isPluginPorts(value['inputs']) &&
    isPluginPorts(value['outputs']) &&
    (value['parameters'] === null ||
      (Array.isArray(value['parameters']) && value['parameters'].every(isPluginParameter)))
  );
}

function isPluginLink(value: unknown): value is PluginLink {
  return (
    isObject(value) &&
    isText(value['from']) &&
    isText(value['to']) &&
    isTextOrNull(value['capacityClass']) &&
    (value['capacityFixed'] === null || isCount(value['capacityFixed']))
  );
}

function isPluginPipeline(value: unknown): value is PluginPipeline {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    isText(value['version']) &&
    isCount(value['contractVersion']) &&
    Array.isArray(value['stages']) &&
    value['stages'].every(isPluginStage) &&
    Array.isArray(value['links']) &&
    value['links'].every(isPluginLink)
  );
}

function isPluginMetadata(value: unknown): value is PluginMetadata {
  if (!isObject(value)) return false;
  const hardware = value['hardwareRequirements'];
  const compatibility = value['compatibility'];
  return (
    isText(value['id']) &&
    isText(value['name']) &&
    isText(value['version']) &&
    isText(value['description']) &&
    isText(value['protocol']) &&
    isTextList(value['supportedSatellites']) &&
    isTextList(value['capabilities']) &&
    isObject(hardware) &&
    isFiniteNumber(hardware['minSampleRate']) &&
    isFiniteNumber(hardware['minBandwidthHz']) &&
    isTextList(hardware['platforms']) &&
    Array.isArray(value['configurationParameters']) &&
    value['configurationParameters'].every(isPluginParameter) &&
    Array.isArray(value['availablePipelines']) &&
    value['availablePipelines'].every(isPluginPipeline) &&
    isTextList(value['outputFormats']) &&
    Array.isArray(value['dependencies']) &&
    value['dependencies'].every((d) => isObject(d) && isText(d['plugin']) && isText(d['minVersion'])) &&
    isObject(compatibility) &&
    isText(compatibility['pluginContract']) &&
    isCount(compatibility['pipelineContract']) &&
    isText(compatibility['stageContract']) &&
    isTextList(compatibility['validatedPlatforms'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/plugins/{id}`. */
export function isPluginDetail(value: unknown): value is PluginDetail {
  if (!isObject(value) || !isPluginSummary(value)) return false;
  const metadata: unknown = (value as Json)['metadata'];
  return metadata === null || isPluginMetadata(metadata);
}

function isPipelineReason(value: unknown): value is PipelineReason {
  return (
    isObject(value) &&
    isText(value['code']) &&
    isText(value['key']) &&
    isTextOrNull(value['stage']) &&
    (value['attempt'] === null || isCount(value['attempt']))
  );
}

function isStandardStateName(value: unknown): value is StandardStateName {
  return typeof value === 'string' && (STANDARD_STATE_NAMES as readonly string[]).includes(value);
}

function isPipelineState(value: unknown): value is PipelineState {
  return (
    isObject(value) &&
    isStandardStateName(value['name']) &&
    (value['reason'] === null || isPipelineReason(value['reason'])) &&
    isText(value['since'])
  );
}

function isPipelineLastError(value: unknown): value is PipelineLastError {
  return isObject(value) && isText(value['code']) && isText(value['message']) && isText(value['time']);
}

function isPipelineSummary(value: unknown): value is PipelineSummary {
  return (
    isObject(value) &&
    isText(value['name']) &&
    isText(value['plugin']) &&
    isText(value['pipeline']) &&
    isText(value['source']) &&
    isTextOrNull(value['satellite']) &&
    typeof value['autostart'] === 'boolean' &&
    isPipelineState(value['state']) &&
    (value['lastError'] === null || isPipelineLastError(value['lastError'])) &&
    (value['restartNeeded'] === undefined || typeof value['restartNeeded'] === 'boolean')
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/pipelines` (and of a `pipelines.state` message). */
export function isPipelineList(value: unknown): value is PipelineList {
  return isObject(value) && Array.isArray(value['instances']) && value['instances'].every(isPipelineSummary);
}

function isPipelineParameter(value: unknown): value is PipelineParameter {
  if (!isPluginParameter(value)) return false;
  const current: unknown = (value as unknown as Json)['value'];
  return typeof current === 'boolean' || isFiniteNumber(current) || isText(current);
}

function isPipelineStage(value: unknown): value is PipelineStage {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['kind']) &&
    isTextOrNull(value['name']) &&
    isTextOrNull(value['version']) &&
    (value['state'] === null || isPipelineState(value['state'])) &&
    Array.isArray(value['parameters']) &&
    value['parameters'].every(isPipelineParameter)
  );
}

function isPipelineTransition(value: unknown): value is PipelineTransition {
  return (
    isObject(value) &&
    isCount(value['sequence']) &&
    isTextOrNull(value['stage']) &&
    isStandardStateName(value['previous']) &&
    isStandardStateName(value['next']) &&
    (value['reason'] === null || isPipelineReason(value['reason'])) &&
    isText(value['time'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/pipelines/{name}` and of the commands. */
export function isPipelineDetail(value: unknown): value is PipelineDetail {
  if (!isObject(value) || !isPipelineSummary(value)) return false;
  const { stages, history } = value;
  return (
    Array.isArray(stages) &&
    stages.every(isPipelineStage) &&
    Array.isArray(history) &&
    history.every(isPipelineTransition)
  );
}

// ---- SDR devices (task 204) -------------------------------------------------------------------

const AVAILABILITY_STATES: readonly string[] = ['free', 'owned', 'error', 'disconnected'];
const CAPABILITY_STATES: readonly string[] = ['live', 'lastKnown', 'unknown'];
const CAPABILITY_SOURCES: readonly string[] = ['live', 'probed', 'lastKnown', 'unknown'];
const SAMPLE_FORMATS: readonly string[] = ['cu8', 'cs16', 'cf32'];
const SETTING_KINDS: readonly string[] = ['bool', 'integer', 'float', 'choice'];

function isSdrReason(value: unknown): value is SdrReason {
  return isObject(value) && isText(value['code']) && isText(value['message']);
}

function isStandardState(value: unknown): boolean {
  return isText(value) && (STANDARD_STATE_NAMES as readonly string[]).includes(value);
}

function isSdrAvailability(value: unknown): value is SdrAvailability {
  if (!isObject(value)) return false;
  const owner = value['owner'];
  return (
    isText(value['state']) &&
    AVAILABILITY_STATES.includes(value['state']) &&
    isTextOrNull(value['lifecycle']) &&
    (value['standardState'] === null || isStandardState(value['standardState'])) &&
    (value['reason'] === null || isSdrReason(value['reason'])) &&
    (owner === null || (isObject(owner) && isText(owner['pipeline']) && isLiveSettings(owner['liveSettings'])))
  );
}

const LIVE_SETTINGS: readonly string[] = ['gain', 'agc', 'biasTee'];

/** `liveSettings` of an owner: absent (an older server), or a list of known settings. */
function isLiveSettings(value: unknown): boolean {
  return value === undefined || (Array.isArray(value) && value.every((item) => isText(item) && LIVE_SETTINGS.includes(item)));
}

function isSdrRemoteServer(value: unknown): boolean {
  return isObject(value) && isText(value['manufacturer']) && isText(value['model']) && isTextOrNull(value['serial']);
}

/** `remote` of a list entry: absent (an older server), `null`, or the description of a remote source. */
function isRemoteSource(value: unknown): boolean {
  if (value === undefined || value === null) return true;
  return (
    isObject(value) &&
    isText(value['sourceId']) &&
    isText(value['name']) &&
    isText(value['protocol']) &&
    isText(value['host']) &&
    isCount(value['port']) &&
    isStandardState(value['driverState']) &&
    (value['driverReason'] === null || isSdrReason(value['driverReason'])) &&
    (value['unreachable'] === null || isSdrReason(value['unreachable'])) &&
    (value['server'] === null || isSdrRemoteServer(value['server'])) &&
    isCount(value['attempt']) &&
    (value['nextAttemptInMs'] === null || isCount(value['nextAttemptInMs']))
  );
}

function isSdrDevice(value: unknown): value is SdrDevice {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['driver']) &&
    isTextOrNull(value['manufacturer']) &&
    isTextOrNull(value['model']) &&
    isTextOrNull(value['serial']) &&
    isTextOrNull(value['firmware']) &&
    typeof value['simulated'] === 'boolean' &&
    (value['stableIdentifier'] === null || typeof value['stableIdentifier'] === 'boolean') &&
    typeof value['detected'] === 'boolean' &&
    typeof value['configured'] === 'boolean' &&
    isSdrAvailability(value['availability']) &&
    isText(value['capabilities']) &&
    CAPABILITY_STATES.includes(value['capabilities']) &&
    isRemoteSource(value['remote'])
  );
}

function isSdrDriverStatus(value: unknown): value is SdrDriverStatus {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isStandardState(value['state']) &&
    (value['reason'] === null || isSdrReason(value['reason'])) &&
    isCount(value['devices']) &&
    typeof value['scanPostponed'] === 'boolean'
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/sdr/devices`. */
export function isSdrDeviceList(value: unknown): value is SdrDeviceList {
  return (
    isObject(value) &&
    isCount(value['revision']) &&
    isTextOrNull(value['lastScan']) &&
    isCount(value['scanIntervalSeconds']) &&
    Array.isArray(value['devices']) &&
    value['devices'].every(isSdrDevice) &&
    Array.isArray(value['drivers']) &&
    value['drivers'].every(isSdrDriverStatus)
  );
}

/** Whether a parsed message has the shape of the data of the `sdr.devices` channel. */
export function isSdrDevicesChanged(value: unknown): value is SdrDevicesChanged {
  return (
    isSdrDeviceList(value) &&
    (value as unknown as Json)['event'] === 'devicesChanged' &&
    isTextList((value as unknown as Json)['detected']) &&
    isTextList((value as unknown as Json)['removed'])
  );
}

/** Whether a parsed body has the shape of `POST /api/v1/sdr/devices/rescan`. */
export function isSdrRescan(value: unknown): value is SdrRescan {
  if (!isSdrDeviceList(value)) return false;
  const scan = (value as unknown as Json)['scan'];
  return (
    isObject(scan) &&
    isCount(scan['added']) &&
    isCount(scan['removed']) &&
    isCount(scan['changed']) &&
    isTextList(scan['postponedDrivers'])
  );
}

function isSdrValueSet(value: unknown): value is SdrValueSet {
  if (!isObject(value)) return false;
  if (value['kind'] === 'list') {
    return Array.isArray(value['values']) && value['values'].every(isFiniteNumber);
  }
  return (
    value['kind'] === 'ranges' &&
    Array.isArray(value['ranges']) &&
    value['ranges'].every(
      (range: unknown) =>
        isObject(range) &&
        isFiniteNumber(range['min']) &&
        isFiniteNumber(range['max']) &&
        isNumberOrNull(range['step']),
    )
  );
}

function isSdrGainStage(value: unknown): value is SdrGainStage {
  if (!isObject(value) || !isText(value['name']) || !isObject(value['scale'])) return false;
  const scale = value['scale'];
  return (
    (scale['kind'] === 'decibels' && isSdrValueSet(scale['values'])) ||
    (scale['kind'] === 'index' && isCount(scale['max']))
  );
}

function isSdrGainModel(value: unknown): value is SdrGainModel {
  return (
    isObject(value) &&
    Array.isArray(value['stages']) &&
    value['stages'].every(isSdrGainStage) &&
    (value['overall'] === null || isSdrValueSet(value['overall'])) &&
    Array.isArray(value['presets']) &&
    value['presets'].every(
      (preset: unknown) => isObject(preset) && isText(preset['name']) && isCount(preset['maxIndex']),
    )
  );
}

function isSdrBiasTee(value: unknown): value is SdrBiasTee {
  return (
    isObject(value) &&
    typeof value['supported'] === 'boolean' &&
    (value['readback'] === null || typeof value['readback'] === 'boolean') &&
    isNumberOrNull(value['voltageMv']) &&
    isNumberOrNull(value['maxCurrentMa']) &&
    isTextList(value['limitations'])
  );
}

function isSdrDeviceSetting(value: unknown): value is SdrDeviceSetting {
  return (
    isObject(value) &&
    isText(value['key']) &&
    isText(value['label']) &&
    isText(value['kind']) &&
    SETTING_KINDS.includes(value['kind']) &&
    isNumberOrNull(value['min']) &&
    isNumberOrNull(value['max']) &&
    isNumberOrNull(value['step']) &&
    isTextList(value['choices']) &&
    (typeof value['default'] === 'boolean' || isFiniteNumber(value['default']) || isText(value['default']))
  );
}

function isSdrCapabilities(value: unknown): value is SdrCapabilities {
  if (!isObject(value)) return false;
  const changes = value['streamingChanges'];
  return (
    isCount(value['revision']) &&
    isSdrValueSet(value['frequencies']) &&
    isSdrValueSet(value['sampleRates']) &&
    (value['bandwidths'] === null || isSdrValueSet(value['bandwidths'])) &&
    isSdrGainModel(value['gain']) &&
    isTextList(value['agcModes']) &&
    isSdrBiasTee(value['biasTee']) &&
    typeof value['temperatureSensor'] === 'boolean' &&
    Array.isArray(value['formats']) &&
    value['formats'].every(
      (format: unknown) =>
        isObject(format) &&
        isText(format['format']) &&
        SAMPLE_FORMATS.includes(format['format']) &&
        isNumberOrNull(format['resolutionBits']),
    ) &&
    isObject(changes) &&
    ['frequency', 'sampleRate', 'bandwidth', 'gain', 'agc', 'biasTee'].every(
      (key) => typeof changes[key] === 'boolean',
    ) &&
    Array.isArray(value['deviceSettings']) &&
    value['deviceSettings'].every(isSdrDeviceSetting)
  );
}

/** Whether a parsed body has the shape of the capability resource and of the probe. */
export function isSdrCapabilitiesAnswer(value: unknown): value is SdrCapabilitiesAnswer {
  return (
    isObject(value) &&
    isText(value['device']) &&
    isText(value['source']) &&
    CAPABILITY_SOURCES.includes(value['source']) &&
    isTextOrNull(value['observedAt']) &&
    (value['capabilities'] === null || isSdrCapabilities(value['capabilities']))
  );
}

/** Whether a parsed body has the shape of the status of an SDR device. */
export function isSdrDeviceStatus(value: unknown): value is SdrDeviceStatus {
  if (!isObject(value) || !isText(value['device']) || !isObject(value['state'])) {
    return false;
  }
  const { state, settings } = value;
  const settingsOk =
    settings === null ||
    (isObject(settings) &&
      isCount(settings['frequencyHz']) &&
      isCount(settings['sampleRateSps']) &&
      (settings['bandwidthHz'] === null || isCount(settings['bandwidthHz'])));
  const remote = value['remote'];
  const remoteOk =
    remote === undefined ||
    remote === null ||
    (isObject(remote) &&
      (remote['nextAttemptInMs'] === null || isCount(remote['nextAttemptInMs'])) &&
      (remote['receivedBytesPerSecond'] === null || typeof remote['receivedBytesPerSecond'] === 'number'));
  const readOnlyOk = value['readOnly'] === undefined || typeof value['readOnly'] === 'boolean';
  return isTextOrNull(state['lifecycle']) && isTextOrNull(state['standardState']) && settingsOk && remoteOk && readOnlyOk;
}

/** Whether a parsed body is the answer of the connection test of a remote source. */
export function isSdrRemoteTest(value: unknown): value is SdrRemoteTest {
  return (
    isObject(value) &&
    isText(value['sourceId']) &&
    isText(value['protocol']) &&
    isText(value['host']) &&
    isCount(value['port']) &&
    typeof value['ok'] === 'boolean' &&
    isCount(value['elapsedMs']) &&
    (value['server'] === null || isSdrRemoteServer(value['server'])) &&
    (value['reason'] === null || isSdrReason(value['reason']))
  );
}

/** Whether a parsed body is the detail a command on an SDR device answers with: the device and its status. */
export function isSdrDeviceDetail(value: unknown): value is { device: unknown; status: SdrDeviceStatus } {
  return isObject(value) && isObject(value['device']) && isSdrDeviceStatus(value['status']);
}

/** Whether a parsed value is the data of the `sdr.status` channel. */
export function isSdrStatusChanged(value: unknown): value is SdrStatusChanged {
  return (
    isObject(value) &&
    value['event'] === 'statusChanged' &&
    Array.isArray(value['devices']) &&
    value['devices'].every(isSdrDeviceStatus)
  );
}

/** Whether a parsed body has the shape of the signal quality resource of a device (task 055). */
export function isSignalQualityInfo(value: unknown): value is SignalQualityInfo {
  if (!isObject(value) || !isText(value['device']) || !isText(value['provenance']) || !isText(value['method'])) {
    return false;
  }
  const { thresholds, band, measurement } = value;
  const bandOk = band === null || (isObject(band) && isFiniteNumber(band['centerHz']) && isFiniteNumber(band['bandwidthHz']));
  const measurementOk =
    measurement === null ||
    (isObject(measurement) &&
      isText(measurement['time']) &&
      isCount(measurement['frameSequence']) &&
      isObject(measurement['band']) &&
      isFiniteNumber(measurement['band']['centerHz']) &&
      isFiniteNumber(measurement['band']['bandwidthHz']) &&
      isCount(measurement['band']['bins']) &&
      isFiniteNumber(measurement['channelPowerDbfs']) &&
      isFiniteNumber(measurement['noisePowerDbfs']) &&
      isFiniteNumber(measurement['noiseDensityDbfsHz']) &&
      isFiniteNumber(measurement['snrDb']) &&
      (measurement['occupiedBandwidthHz'] === null || isFiniteNumber(measurement['occupiedBandwidthHz'])) &&
      ['none', 'weak', 'usable', 'good'].includes(measurement['level'] as string));
  return (
    isObject(thresholds) &&
    isFiniteNumber(thresholds['weakSnrDb']) &&
    isFiniteNumber(thresholds['usableSnrDb']) &&
    isFiniteNumber(thresholds['goodSnrDb']) &&
    isFiniteNumber(thresholds['occupiedMinSnrDb']) &&
    isFiniteNumber(thresholds['occupiedFraction']) &&
    isFiniteNumber(thresholds['noiseCutDb']) &&
    isCount(thresholds['minBandBins']) &&
    bandOk &&
    measurementOk
  );
}

/** Whether a parsed body has the shape of the spectrum resource of a device. */
export function isSpectrumInfo(value: unknown): value is SpectrumInfo {
  if (!isObject(value) || !isText(value['device'])) {
    return false;
  }
  const { config, limits, format, status } = value;
  return (
    isObject(config) &&
    isCount(config['fftSize']) &&
    isText(config['window']) &&
    isCount(config['framesPerSecond']) &&
    isText(config['averageMode']) &&
    isCount(config['averageCount']) &&
    isCount(config['averageTimeConstantMs']) &&
    isObject(limits) &&
    isCount(limits['fftSizeMin']) &&
    isCount(limits['fftSizeMax']) &&
    isCount(limits['maxFramesPerSecond']) &&
    isTextList(limits['windows']) &&
    isTextList(limits['averageModes']) &&
    isCount(limits['averageCountMin']) &&
    isCount(limits['averageCountMax']) &&
    isCount(limits['averageTimeConstantMinMs']) &&
    isCount(limits['averageTimeConstantMaxMs']) &&
    isCount(limits['widthMin']) &&
    isCount(limits['widthMax']) &&
    isCount(limits['widthDefault']) &&
    isObject(format) &&
    isCount(format['version']) &&
    isFiniteNumber(format['floorDb']) &&
    isFiniteNumber(format['stepDb']) &&
    isObject(status) &&
    typeof status['running'] === 'boolean'
  );
}

// ---- the reception history (task 170) ----------------------------------------------------------

/** The predicted pass of a gated reception (task 303). */
function isReceptionPass(value: unknown): boolean {
  return (
    isObject(value) &&
    value['estimate'] === true &&
    isText(value['aos']) &&
    isText(value['los']) &&
    typeof value['maxElevationDeg'] === 'number' &&
    Number.isFinite(value['maxElevationDeg'])
  );
}

function isFiniteOrNull(value: unknown): boolean {
  return value === null || (typeof value === 'number' && Number.isFinite(value));
}

function isReceptionQuality(value: unknown): boolean {
  return (
    value === null ||
    (isObject(value) &&
      isText(value['indicator']) &&
      isCount(value['samples']) &&
      typeof value['min'] === 'number' &&
      typeof value['avg'] === 'number' &&
      typeof value['max'] === 'number')
  );
}

function isReceptionStatistics(value: unknown): boolean {
  return (
    isObject(value) &&
    isCountOrNull(value['packetsReceived']) &&
    isCountOrNull(value['packetsLost']) &&
    isCountOrNull(value['decodingErrors']) &&
    isCountOrNull(value['filesReconstructed']) &&
    isCountOrNull(value['imagesReceived']) &&
    isCountOrNull(value['sampleLoss']) &&
    isCountOrNull(value['bufferOverruns']) &&
    isReceptionQuality(value['quality'])
  );
}

function isReception(value: unknown): value is Reception {
  if (!isObject(value) || !isObject(value['source'])) return false;
  const source = value['source'];
  const reason = value['endReason'];
  return (
    isText(value['id']) &&
    isText(value['instance']) &&
    isText(value['startedAt']) &&
    isTextOrNull(value['endedAt']) &&
    typeof value['endedAtIsCheckpoint'] === 'boolean' &&
    typeof value['inProgress'] === 'boolean' &&
    (reason === null || reason === 'stopped' || reason === 'error' || reason === 'interrupted') &&
    isTextOrNull(value['endDetail']) &&
    isTextOrNull(value['lastCheckpointAt']) &&
    isTextOrNull(value['satellite']) &&
    isCountOrNull(value['satelliteVersion']) &&
    isText(value['plugin']) &&
    isTextOrNull(value['pluginVersion']) &&
    isText(value['pipeline']) &&
    isTextOrNull(value['pipelineVersion']) &&
    (source['kind'] === 'device' || source['kind'] === 'playback') &&
    typeof source['playback'] === 'boolean' &&
    isText(source['id']) &&
    isTextOrNull(source['model']) &&
    isTextOrNull(source['serial']) &&
    isCountOrNull(value['frequencyHz']) &&
    isCountOrNull(value['sampleRateHz']) &&
    (value['pass'] === undefined || value['pass'] === null || isReceptionPass(value['pass'])) &&
    isFiniteOrNull(value['productCount']) &&
    isCount(value['productCount']) &&
    isReceptionStatistics(value['statistics'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/receptions`. */
export function isReceptionList(value: unknown): value is ReceptionList {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isReception) &&
    isCount(value['total']) &&
    isCount(value['offset']) &&
    isPositiveCount(value['limit']) &&
    isText(value['now'])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/receptions/{id}`. */
export function isReceptionDetail(value: unknown): value is ReceptionDetail {
  return isObject(value) && isReception(value['reception']) && isText(value['now']);
}

/** Whether a parsed body has the shape of `GET /api/v1/receptions/facets`. */
const RECEPTION_SETTINGS: readonly string[] = ['gain', 'agc', 'biasTee'];

function isReceptionSettingChange(value: unknown): value is ReceptionSettingChange {
  return (
    isObject(value) &&
    isText(value['reception']) &&
    typeof value['seq'] === 'number' &&
    isText(value['changedAt']) &&
    isText(value['setting']) &&
    RECEPTION_SETTINGS.includes(value['setting']) &&
    'previous' in value &&
    'value' in value &&
    isTextOrNull(value['actor'])
  );
}

/** `GET /api/v1/receptions/setting-changes` (task 262). */
export function isReceptionSettingChanges(value: unknown): value is ReceptionSettingChanges {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isReceptionSettingChange) &&
    isCount(value['total']) &&
    isCount(value['offset']) &&
    isCount(value['limit']) &&
    isText(value['from']) &&
    isText(value['to'])
  );
}

export function isReceptionFacets(value: unknown): value is ReceptionFacets {
  return (
    isObject(value) &&
    Array.isArray(value['satellites']) &&
    value['satellites'].every(isText) &&
    Array.isArray(value['pipelines']) &&
    value['pipelines'].every(isText)
  );
}

/** Whether a message of `receptions.history` has the documented shape. */
export function isReceptionsChanged(value: unknown): value is ReceptionsChanged {
  return (
    isObject(value) &&
    (value['event'] === 'opened' || value['event'] === 'checkpointed' || value['event'] === 'closed') &&
    isText(value['id'])
  );
}

function isQualityPoint(value: unknown): value is QualityPoint {
  return (
    Array.isArray(value) &&
    value.length === 7 &&
    isText(value[0]) &&
    isNumberOrNull(value[1]) &&
    isNumberOrNull(value[2]) &&
    isNumberOrNull(value[3]) &&
    isNumberOrNull(value[4]) &&
    isCount(value[5]) &&
    isCount(value[6])
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/quality/measurements`. */
export function isQualityMeasurements(value: unknown): value is QualityMeasurements {
  return (
    isObject(value) &&
    typeof value['enabled'] === 'boolean' &&
    isCount(value['keepDays']) &&
    Array.isArray(value['measurements']) &&
    value['measurements'].every(
      (item: unknown) =>
        isObject(item) &&
        isText(item['name']) &&
        isTextOrNull(item['unit']) &&
        (item['provenance'] === null || (isText(item['provenance']) && PROVENANCES.some((p) => p === item['provenance']))) &&
        typeof item['current'] === 'boolean' &&
        isText(item['lastStoredAt']),
    )
  );
}

/** Whether a parsed body has the shape of `GET /api/v1/quality/series`. */
export function isQualitySeriesAnswer(value: unknown): value is QualitySeriesAnswer {
  return (
    isObject(value) &&
    isCount(value['bucketMinutes']) &&
    Array.isArray(value['series']) &&
    value['series'].every(
      (item: unknown) =>
        isObject(item) && isText(item['name']) && isTextOrNull(item['unit']) && Array.isArray(item['points']) && item['points'].every(isQualityPoint),
    )
  );
}

// ---- antenna alignment (task 114) --------------------------------------------------------------

function isAlignmentMetric(value: unknown): value is AlignmentMetric {
  return (
    isObject(value) &&
    (value['value'] === null || isFiniteNumber(value['value'])) &&
    isTextOrNull(value['provenance']) &&
    isTextOrNull(value['sampledAt'])
  );
}

/** Whether a parsed body has the shape of the alignment signal. */
export function isAlignmentSignal(value: unknown): value is AlignmentSignal {
  if (!isObject(value) || !isText(value['time']) || !isCount(value['minIntervalMs']) || !isText(value['degradation'])) {
    return false;
  }
  const { spectrum, decoder } = value;
  return (
    isObject(spectrum) &&
    isText(spectrum['state']) &&
    isText(spectrum['provenance']) &&
    isTextOrNull(spectrum['device']) &&
    isTextOrNull(spectrum['measuredAt']) &&
    isNumberOrNull(spectrum['snrDb']) &&
    isNumberOrNull(spectrum['channelPowerDbfs']) &&
    isTextOrNull(spectrum['level']) &&
    isObject(decoder) &&
    isText(decoder['state']) &&
    isAlignmentMetric(decoder['channelErrorRatePercent']) &&
    isAlignmentMetric(decoder['signalLevelDbfs']) &&
    isAlignmentMetric(decoder['framesSynchronized']) &&
    isAlignmentMetric(decoder['syncLosses'])
  );
}

/** Whether a parsed value is an applied gain: exactly one of the three forms of the SDR status. */
export function isSdrAppliedGain(value: unknown): value is SdrAppliedGain {
  if (!isObject(value)) return false;
  if ('overallDb' in value) return isFiniteNumber(value['overallDb']);
  if ('preset' in value) return isText(value['preset']) && isCount(value['index']);
  const { stages } = value;
  return (
    Array.isArray(stages) &&
    stages.every(
      (stage) =>
        isObject(stage) &&
        isText(stage['stage']) &&
        isNumberOrNull(stage['db']) &&
        (stage['index'] === null || isCount(stage['index'])),
    )
  );
}

function isAlignmentEntry(value: unknown): value is AlignmentEntry {
  if (!isObject(value) || !isCount(value['id']) || !isText(value['recordedAt']) || !isText(value['notes'])) return false;
  const { spectrum, decoder, gain } = value;
  return (
    (gain === undefined || gain === null || isSdrAppliedGain(gain)) &&
    isTextOrNull(value['device']) &&
    isTextOrNull(value['satellite']) &&
    isNumberOrNull(value['azimuthDeg']) &&
    isNumberOrNull(value['elevationDeg']) &&
    isNumberOrNull(value['skewDeg']) &&
    (spectrum === null ||
      (isObject(spectrum) &&
        isFiniteNumber(spectrum['snrDb']) &&
        isFiniteNumber(spectrum['channelPowerDbfs']) &&
        isText(spectrum['level']) &&
        isText(spectrum['provenance']))) &&
    (decoder === null ||
      (isObject(decoder) &&
        isNumberOrNull(decoder['channelErrorRatePercent']) &&
        isNumberOrNull(decoder['signalLevelDbfs']) &&
        isText(decoder['provenance'])))
  );
}

/** Whether a parsed body is one entry of the alignment log. */
export function isAlignmentEntryBody(value: unknown): value is AlignmentEntry {
  return isAlignmentEntry(value);
}

/** Whether a parsed body has the shape of the alignment log. */
export function isAlignmentLog(value: unknown): value is AlignmentLog {
  return (
    isObject(value) &&
    isCount(value['limit']) &&
    Array.isArray(value['entries']) &&
    value['entries'].every(isAlignmentEntry)
  );
}

/** Whether a parsed body is the state of the alignment assistant. */
export function isAlignmentAssistant(value: unknown): value is AlignmentAssistant {
  if (!isObject(value) || !('session' in value)) return false;
  const session = value['session'];
  return (
    session === null ||
    (isObject(session) &&
      isText(session['startedAt']) &&
      isText(session['updatedAt']) &&
      isCount(session['step']) &&
      isTextOrNull(session['satellite']) &&
      isTextOrNull(session['completedAt']))
  );
}

/** Whether a parsed body is the answer of a clear of the alignment assistant. */
export function isAlignmentAssistantCleared(value: unknown): value is { cleared: boolean } {
  return isObject(value) && typeof value['cleared'] === 'boolean';
}

/** Whether a parsed body is the answer of a delete of an alignment entry. */
export function isAlignmentDeleted(value: unknown): value is { deleted: number } {
  return isObject(value) && isCount(value['deleted']);
}

// ---- the orbital data of the antenna alignment (task 110) -------------------------------------

function isOrbitalFormat(value: unknown): value is OrbitalFormat {
  return value === 'tle' || value === 'omm-json';
}

function isOrbitalOutcome(value: unknown): value is OrbitalOutcome {
  return (
    value === 'inserted' || value === 'replaced' || value === 'refreshed' || value === 'keptNewer' || value === 'full'
  );
}

function isOrbitalAgeStateOrNull(value: unknown): value is OrbitalAgeState | null {
  return value === null || value === 'fresh' || value === 'warning';
}

function isBooleanOrNull(value: unknown): value is boolean | null {
  return value === null || typeof value === 'boolean';
}

function isOrbitalSource(value: unknown): value is OrbitalSource {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    isText(value['url']) &&
    isOrbitalFormat(value['format'])
  );
}

/** Whether a parsed value is a set of stored orbital elements. */
export function isOrbitalElements(value: unknown): value is OrbitalElements {
  return (
    isObject(value) &&
    isCount(value['noradId']) &&
    isTextOrNull(value['name']) &&
    typeof value['valid'] === 'boolean' &&
    isTextOrNull(value['problem']) &&
    isTextOrNull(value['epoch']) &&
    isCountOrNull(value['ageSeconds']) &&
    isOrbitalAgeStateOrNull(value['ageState']) &&
    isCount(value['warnAfterDays']) &&
    isOrbitalFormat(value['format']) &&
    isText(value['source']) &&
    isText(value['fetchedAt']) &&
    isCount(value['fetchedAgeSeconds']) &&
    isBooleanOrNull(value['geosynchronous']) &&
    isNumberOrNull(value['inclinationDeg']) &&
    isNumberOrNull(value['eccentricity']) &&
    isNumberOrNull(value['meanMotionRevPerDay']) &&
    isText(value['raw'])
  );
}

function isOrbitalStoredItem(value: unknown): value is OrbitalStoredItem {
  return (
    isObject(value) && isCount(value['noradId']) && isText(value['source']) && isOrbitalOutcome(value['outcome'])
  );
}

function isOrbitalRejectedItem(value: unknown): value is OrbitalRejectedItem {
  return (
    isObject(value) &&
    isCount(value['position']) &&
    isTextOrNull(value['label']) &&
    isText(value['code']) &&
    isText(value['detail'])
  );
}

function isOrbitalRefreshError(value: unknown): value is OrbitalRefreshError {
  return (
    isObject(value) &&
    isText(value['source']) &&
    isCountOrNull(value['noradId']) &&
    isText(value['code']) &&
    isText(value['detail'])
  );
}

/** Whether a parsed value is the state of the magnetic model. */
export function isMagneticModelState(value: unknown): value is MagneticModelState {
  const textOrNull = (v: unknown) => v === null || typeof v === 'string';
  const numberOrNull = (v: unknown) => v === null || (typeof v === 'number' && Number.isFinite(v));
  return (
    isObject(value) &&
    (value['state'] === 'available' || value['state'] === 'expired' || value['state'] === 'missing') &&
    textOrNull(value['name']) &&
    numberOrNull(value['epoch']) &&
    numberOrNull(value['validUntil']) &&
    textOrNull(value['release']) &&
    textOrNull(value['updatedAt']) &&
    typeof value['source'] === 'string' &&
    typeof value['canUpdate'] === 'boolean'
  );
}

/** Whether a parsed value is the report of a refresh. */
export function isOrbitalRefreshReport(value: unknown): value is OrbitalRefreshReport {
  return (
    isObject(value) &&
    (value['trigger'] === 'manual' || value['trigger'] === 'scheduled') &&
    isText(value['startedAt']) &&
    isText(value['finishedAt']) &&
    isCount(value['requests']) &&
    Array.isArray(value['stored']) &&
    value['stored'].every(isOrbitalStoredItem) &&
    isCount(value['ignored']) &&
    Array.isArray(value['errors']) &&
    value['errors'].every(isOrbitalRefreshError) &&
    Array.isArray(value['rejected']) &&
    value['rejected'].every(isOrbitalRejectedItem)
  );
}

function isOrbitalSatellite(value: unknown): value is OrbitalSatellite {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    (value['kind'] === 'builtin' || value['kind'] === 'operator') &&
    (value['orbit'] === 'geostationary' || value['orbit'] === 'other') &&
    isCountOrNull(value['noradId']) &&
    (value['elements'] === null || isOrbitalElements(value['elements']))
  );
}

function isOrbitalFetch(value: unknown): value is OrbitalFetch {
  return (
    isObject(value) &&
    typeof value['enabled'] === 'boolean' &&
    typeof value['available'] === 'boolean' &&
    isCount(value['refreshHours']) &&
    isCount(value['warnAfterDays']) &&
    Array.isArray(value['sources']) &&
    value['sources'].every(isOrbitalSource) &&
    typeof value['running'] === 'boolean' &&
    (value['lastRefresh'] === null || isOrbitalRefreshReport(value['lastRefresh']))
  );
}

/** Whether a parsed body is `GET /api/v1/antenna/orbital`. */
export function isOrbitalOverview(value: unknown): value is OrbitalOverview {
  return (
    isObject(value) &&
    isOrbitalFetch(value['fetch']) &&
    Array.isArray(value['satellites']) &&
    value['satellites'].every(isOrbitalSatellite) &&
    Array.isArray(value['other']) &&
    value['other'].every(isOrbitalElements)
  );
}

/** Whether a parsed body is the answer of an upload of orbital elements. */
export function isOrbitalUploadResult(value: unknown): value is OrbitalUploadResult {
  return (
    isObject(value) &&
    Array.isArray(value['stored']) &&
    value['stored'].every(isOrbitalStoredItem) &&
    isCount(value['ignored']) &&
    Array.isArray(value['rejected']) &&
    value['rejected'].every(isOrbitalRejectedItem)
  );
}

/** Whether a parsed body is the answer of a delete of stored elements. */
export function isOrbitalDeleted(value: unknown): value is { noradId: number } {
  return isObject(value) && isCount(value['noradId']);
}

function isOrbitalVector(value: unknown): value is OrbitalVector {
  return (
    isObject(value) && isFiniteNumber(value['xKm']) && isFiniteNumber(value['yKm']) && isFiniteNumber(value['zKm'])
  );
}

/** Whether a parsed body is a position calculated from orbital elements. */
export function isOrbitalPosition(value: unknown): value is OrbitalPosition {
  return (
    isObject(value) &&
    isCount(value['noradId']) &&
    isTextOrNull(value['name']) &&
    isText(value['time']) &&
    isText(value['epoch']) &&
    isFiniteNumber(value['offsetSeconds']) &&
    (value['ageState'] === 'fresh' || value['ageState'] === 'warning') &&
    isCount(value['warnAfterDays']) &&
    isText(value['source']) &&
    isText(value['fetchedAt']) &&
    isOrbitalVector(value['eci']) &&
    isOrbitalVector(value['eciVelocityKmS']) &&
    isOrbitalVector(value['ecef']) &&
    isFiniteNumber(value['latitudeDeg']) &&
    isFiniteNumber(value['longitudeDeg']) &&
    isFiniteNumber(value['altitudeKm'])
  );
}

function isPointingElements(value: unknown): value is PointingElements {
  return (
    isObject(value) &&
    isCount(value['noradId']) &&
    isText(value['epoch']) &&
    isFiniteNumber(value['ageSeconds']) &&
    (value['ageState'] === 'fresh' || value['ageState'] === 'warning') &&
    isCount(value['warnAfterDays']) &&
    isText(value['source']) &&
    isText(value['fetchedAt'])
  );
}

const POINTING_POLARIZATIONS: readonly unknown[] = ['vertical', 'horizontal', 'rightHandCircular', 'leftHandCircular'];

function isPointingSatellite(value: unknown): boolean {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    (value['kind'] === 'builtin' || value['kind'] === 'operator') &&
    (value['orbit'] === 'geostationary' || value['orbit'] === 'other') &&
    isCountOrNull(value['noradId'])
  );
}

function isPointingPosition(value: unknown): boolean {
  return (
    isObject(value) &&
    (value['source'] === 'nominal' || value['source'] === 'orbital') &&
    isNumberOrNull(value['nominalLongitudeDeg']) &&
    (value['elements'] === null || isPointingElements(value['elements']))
  );
}

function isPointingElevation(value: unknown): boolean {
  if (!isObject(value)) return false;
  const refraction = value['refraction'];
  return (
    isFiniteNumber(value['geometricDeg']) &&
    isNumberOrNull(value['apparentDeg']) &&
    isFiniteNumber(value['usedDeg']) &&
    isObject(refraction) &&
    typeof refraction['enabled'] === 'boolean' &&
    isText(refraction['model']) &&
    isFiniteNumber(refraction['deg'])
  );
}

function isPointingVisibility(value: unknown): boolean {
  return (
    isObject(value) &&
    (value['state'] === 'visible' || value['state'] === 'belowMask' || value['state'] === 'belowHorizon') &&
    isFiniteNumber(value['maskDeg']) &&
    typeof value['lowElevationWarning'] === 'boolean' &&
    isFiniteNumber(value['lowElevationThresholdDeg'])
  );
}

function isPointingSkew(value: unknown): boolean {
  return (
    isObject(value) &&
    (value['state'] === 'available' || value['state'] === 'notApplicable' || value['state'] === 'unavailable') &&
    isTextOrNull(value['reason']) &&
    isNumberOrNull(value['deg']) &&
    (value['polarization'] === null || POINTING_POLARIZATIONS.includes(value['polarization']))
  );
}

const PASS_STATUSES: readonly unknown[] = ['predicted', 'alwaysVisible', 'neverVisible', 'noElements', 'failed'];

function isPassSatellite(value: unknown): boolean {
  return (
    isPointingSatellite(value) &&
    isObject(value) &&
    PASS_STATUSES.includes(value['status']) &&
    (value['positionSource'] === null || value['positionSource'] === 'nominal' || value['positionSource'] === 'orbital') &&
    (value['elements'] === null || isPointingElements(value['elements'])) &&
    isCount(value['passCount']) &&
    isNumberOrNull(value['elevationDeg']) &&
    isTextList(value['warnings'])
  );
}

function isPassPoint(value: unknown): boolean {
  return (
    isObject(value) &&
    isText(value['time']) &&
    isNumberOrNull(value['azimuthDeg']) &&
    isFiniteNumber(value['elevationDeg']) &&
    isFiniteNumber(value['rangeKm']) &&
    isFiniteNumber(value['rangeRateKmS']) &&
    isNumberOrNull(value['dopplerHz'])
  );
}

function isPass(value: unknown): boolean {
  return (
    isObject(value) &&
    isText(value['satelliteId']) &&
    isPassPoint(value['rise']) &&
    isPassPoint(value['culmination']) &&
    isPassPoint(value['set']) &&
    isFiniteNumber(value['maxElevationDeg']) &&
    isFiniteNumber(value['durationSeconds']) &&
    (value['direction'] === 'northbound' || value['direction'] === 'southbound') &&
    typeof value['startsBeforeWindow'] === 'boolean' &&
    typeof value['endsAfterWindow'] === 'boolean' &&
    Array.isArray(value['path']) &&
    value['path'].every(isPassPoint)
  );
}

/** Whether a parsed body is `GET /api/v1/antenna/passes`. */
export function isPassPrediction(value: unknown): value is PassPrediction {
  if (!isObject(value)) return false;
  const mask = value['horizonMask'];
  const satellites = value['satellites'];
  const passes = value['passes'];
  return (
    value['estimate'] === true &&
    isText(value['from']) &&
    isText(value['to']) &&
    isCount(value['hours']) &&
    isFiniteNumber(value['minElevationDeg']) &&
    Array.isArray(mask) &&
    mask.every((point) => isObject(point) && isFiniteNumber(point['azimuthDeg']) && isFiniteNumber(point['elevationDeg'])) &&
    typeof value['refraction'] === 'boolean' &&
    isNumberOrNull(value['frequencyHz']) &&
    Array.isArray(satellites) &&
    satellites.every(isPassSatellite) &&
    Array.isArray(passes) &&
    passes.every(isPass) &&
    typeof value['truncated'] === 'boolean'
  );
}

const SATELLITE_REFUSALS: readonly unknown[] = ['notTransmitting', 'testingPasses', 'belowHorizon', 'onHorizon', 'testingLargeDish', 'testing'];

/** Whether a parsed body is `GET /api/v1/antenna/alignment/phone`. */
export function isAlignmentPhone(value: unknown): value is { connected: boolean } {
  return isObject(value) && typeof value['connected'] === 'boolean';
}

/** Whether a parsed body is `GET /api/v1/system/certificate`; only the origin of the certificate is read. */
export function isStationCertificate(value: unknown): value is { https: 'off' | 'files' | 'generated'; phonePort?: number | null } {
  if (!isObject(value)) return false;
  const port = value['phonePort'];
  return (value['https'] === 'off' || value['https'] === 'files' || value['https'] === 'generated') && (port === undefined || port === null || typeof port === 'number');
}

/** Whether a parsed body is `GET /api/v1/antenna/satellites`. */
export function isSatelliteOfferAnswer(value: unknown): value is SatelliteOfferAnswer {
  return (
    isObject(value) &&
    typeof value['located'] === 'boolean' &&
    typeof value['lowestElevationDeg'] === 'number' &&
    (value['best'] === null || typeof value['best'] === 'string') &&
    Array.isArray(value['satellites']) &&
    value['satellites'].every(
      (item: unknown) =>
        isObject(item) &&
        typeof item['id'] === 'string' &&
        typeof item['name'] === 'string' &&
        isNumberOrNull(item['elevationDeg']) &&
        typeof item['receivable'] === 'boolean' &&
        (item['reason'] === null || SATELLITE_REFUSALS.includes(item['reason'])) &&
        typeof item['needsClearHorizon'] === 'boolean',
    )
  );
}

/** Whether a parsed body is `GET /api/v1/antenna/pointing`. */
export function isPointing(value: unknown): value is Pointing {
  if (!isObject(value)) return false;
  const azimuth = value['azimuth'];
  const declination = value['magneticDeclination'];
  return (
    isPointingSatellite(value['satellite']) &&
    isText(value['time']) &&
    isPointingPosition(value['position']) &&
    isObject(azimuth) &&
    typeof azimuth['defined'] === 'boolean' &&
    isNumberOrNull(azimuth['trueDeg']) &&
    isNumberOrNull(azimuth['magneticDeg']) &&
    (declination === null ||
      (isObject(declination) && isFiniteNumber(declination['deg']) && isText(declination['source']))) &&
    isFiniteNumber(value['rangeKm']) &&
    isPointingElevation(value['elevation']) &&
    isPointingVisibility(value['visibility']) &&
    isPointingSkew(value['skew']) &&
    isTextList(value['warnings'])
  );
}

const USER_ROLES: readonly string[] = ['viewer', 'operator', 'admin'];

function isSessionUser(value: unknown): value is SessionUser {
  return (
    isObject(value) &&
    typeof value['name'] === 'string' &&
    typeof value['role'] === 'string' &&
    USER_ROLES.includes(value['role']) &&
    (value['mustChangePassword'] === undefined || typeof value['mustChangePassword'] === 'boolean')
  );
}

function isSetupState(value: unknown): value is SetupState {
  return isObject(value) && typeof value['open'] === 'boolean' && typeof value['codeRequired'] === 'boolean';
}

export function isAuthSession(value: unknown): value is AuthSession {
  return (
    isObject(value) &&
    typeof value['authenticationActive'] === 'boolean' &&
    (value['user'] === null || isSessionUser(value['user'])) &&
    isPermissionList(value['permissions']) &&
    (value['setup'] === undefined || isSetupState(value['setup']))
  );
}

function isPermissionList(value: unknown): value is string[] {
  return Array.isArray(value) && value.every((name) => typeof name === 'string');
}

export function isSignedIn(value: unknown): value is SignedIn {
  return isObject(value) && isSessionUser(value['user']) && isPermissionList(value['permissions']);
}

/** A `204 No Content` answer: the client reads its empty body as `null`. */
export function isNoContent(value: unknown): value is null {
  return value === null;
}

function isUserSummary(value: unknown): value is UserSummary {
  return (
    isObject(value) &&
    typeof value['id'] === 'number' &&
    typeof value['name'] === 'string' &&
    typeof value['role'] === 'string' &&
    USER_ROLES.includes(value['role']) &&
    typeof value['enabled'] === 'boolean' &&
    typeof value['createdAt'] === 'string' &&
    (value['lastSignInAt'] === null || typeof value['lastSignInAt'] === 'string') &&
    typeof value['mustChangePassword'] === 'boolean' &&
    typeof value['sessions'] === 'number'
  );
}

/** `GET /api/v1/users`. */
export function isUserList(value: unknown): value is UserList {
  return (
    isObject(value) &&
    Array.isArray(value['users']) &&
    value['users'].every(isUserSummary) &&
    Array.isArray(value['roles']) &&
    value['roles'].every((role) => typeof role === 'string' && USER_ROLES.includes(role))
  );
}

/** `POST /api/v1/users`: the created user. */
export function isUserCreated(value: unknown): value is UserSummary {
  return isUserSummary(value);
}

function isSessionSummary(value: unknown): value is SessionSummary {
  return (
    isObject(value) &&
    typeof value['id'] === 'number' &&
    typeof value['userId'] === 'number' &&
    typeof value['userName'] === 'string' &&
    typeof value['createdAt'] === 'string' &&
    typeof value['lastUsedAt'] === 'string' &&
    typeof value['expiresAt'] === 'string' &&
    typeof value['clientAddress'] === 'string' &&
    typeof value['userAgent'] === 'string' &&
    typeof value['current'] === 'boolean'
  );
}

/** `GET /api/v1/sessions`. */
export function isSessionList(value: unknown): value is SessionList {
  return isObject(value) && Array.isArray(value['sessions']) && value['sessions'].every(isSessionSummary);
}

/** `DELETE /api/v1/sessions` and `DELETE /api/v1/users/{id}/sessions`. */
export function isRevokedSessions(value: unknown): value is RevokedSessions {
  return isObject(value) && typeof value['revoked'] === 'number';
}

// ---- the logs (task 156) -----------------------------------------------------------------------------

function isLogEntry(value: unknown): value is LogEntry {
  return (
    isObject(value) &&
    isCount(value['seq']) &&
    isText(value['time']) &&
    LOG_LEVELS.some((level) => level === value['level']) &&
    LOG_CATEGORIES.some((category) => category === value['category']) &&
    isText(value['message']) &&
    isObject(value['fields']) &&
    Object.values(value['fields']).every(isText)
  );
}

/** `GET /api/v1/logs`. */
export function isLogsPage(value: unknown): value is LogsPage {
  return (
    isObject(value) &&
    Array.isArray(value['entries']) &&
    value['entries'].every(isLogEntry) &&
    isCount(value['total']) &&
    typeof value['complete'] === 'boolean' &&
    typeof value['more'] === 'boolean' &&
    isCount(value['offset']) &&
    isCount(value['limit']) &&
    (value['source'] === 'files' || value['source'] === 'memory')
  );
}

/** A message of `logs.entries`. */
export function isLogBatch(value: unknown): value is LogBatch {
  return (
    isObject(value) &&
    Array.isArray(value['entries']) &&
    value['entries'].every(isLogEntry) &&
    isCount(value['skipped'])
  );
}
