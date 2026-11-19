// SPDX-License-Identifier: GPL-3.0-or-later

import { createApiClient } from './client';
import { createSocketClient } from './socket';

export { API_PREFIX, DEFAULT_TIMEOUT_MS, createApiClient } from './client';
export type { ApiClient, ApiClientOptions, HttpMethod, RequestOptions } from './client';
export { ApiClientError, CLIENT_ERROR_CODES, isApiClientError } from './errors';
export type { ApiErrorKind } from './errors';
export {
  DEFAULT_BACKOFF,
  SOCKET_PATH,
  createSocketClient,
  reconnectDelay,
} from './socket';
export type {
  BackoffOptions,
  ConnectionState,
  SocketClient,
  SocketClientOptions,
  SocketFactory,
  SocketLike,
  SocketSubscriber,
  SpectrumSubscriber,
  SpectrumSubscription,
} from './socket';
export { decodeSpectrumFrame } from './spectrumFrame';
export type { SpectrumFrame } from './spectrumFrame';
export {
  MONITOR_CHANNEL,
  PIPELINES_CHANNEL,
  PROVENANCES,
  SDR_DEVICES_CHANNEL,
  SDR_STATUS_CHANNEL,
  SPECTRUM_CHANNEL,
  SYSTEM_STATUS_CHANNEL,
} from './types';
export type {
  ApiErrorBody,
  ChannelEvent,
  ConfigDocument,
  ConfigField,
  ConfigIssue,
  ConfigSaved,
  ConfigSchema,
  ConfigValidation,
  FieldProblem,
  Measurement,
  MonitorHistory,
  MonitorSnapshot,
  PipelineCommand,
  PipelineDetail,
  PipelineList,
  PipelineParameterChange,
  PipelineSummary,
  PluginDetail,
  PluginList,
  PluginMetadata,
  PluginStateName,
  PluginSummary,
  Provenance,
  SatelliteList,
  SatelliteProfile,
  SatelliteProfileView,
  SatelliteSelected,
  SdrAvailability,
  SdrAvailabilityState,
  AlignmentEntry,
  AlignmentEntryRequest,
  AlignmentLog,
  AlignmentMetric,
  AlignmentSignal,
  AlignmentSpectrumState,
  SdrBiasTee,
  SdrBiasTeeStatus,
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrCapabilitiesSource,
  SdrCapabilitiesState,
  SdrDevice,
  SdrDeviceList,
  SdrDeviceSetting,
  SdrDevicesChanged,
  SdrDeviceStatus,
  SdrSampleLoss,
  SdrTemperature,
  SdrSettingsRequest,
  SdrStatusChanged,
  SpectrumConfig,
  SpectrumInfo,
  SdrDriverStatus,
  SdrGainModel,
  SdrGainPreset,
  SdrGainScale,
  SdrGainStage,
  SdrReason,
  SdrRescan,
  SdrSampleFormat,
  SdrSettingKind,
  SdrStreamFormat,
  SdrStreamingChanges,
  SdrValueRange,
  SdrValueSet,
  HistoryEntry,
  ProductDetail,
  ProductHistory,
  ProductMetadata,
  SourceHeader,
  ProductItem,
  ProductList,
  ProductQuery,
  TilesManifest,
  ProductsChanged,
  ProductStatus,
  SatelliteStatus,
  ServerMessage,
  SocketServerError,
  StandardStateName,
  StateInfo,
  StateReason,
  SystemInfo,
  SystemStatusData,
} from './types';

/** The client the interface uses: same origin as the page. */
export const api = createApiClient();

/**
 * The WebSocket client the interface uses: one shared connection to the origin of the page. It
 * connects when the interface calls `socket.connect()`.
 */
export const socket = createSocketClient();
