// SPDX-License-Identifier: GPL-3.0-or-later

import {
  ALERTS_PATH,
  alertsQueryString,
  isAlertAcknowledged,
  isAlertChannels,
  isAlertChannelSecret,
  isAlertDeliveryOutcome,
  isAlertRules,
  isAlertsPage,
  type AlertAcknowledged,
  type AlertChannels,
  type AlertChannelSecret,
  type AlertDeliveryOutcome,
  type AlertRules,
  type AlertsPage,
  type AlertsQuery,
} from './alerts';
import { ApiClientError, CLIENT_ERROR_CODES } from './errors';
import { logsQueryString } from './logs';
import {
  historyQueryString,
  isHistoryAnswer,
  isSeriesList,
  METRICS_HISTORY_PATH,
  METRICS_SERIES_PATH,
  type HistoryAnswer,
  type HistoryQuery,
  type SeriesList,
} from './metricsHistory';
import { isMapOverlay, type MapLayerId, type MapOverlay } from './overlay';
import {
  PUBLIC_GALLERY_PATH,
  type PublicGallery,
  type PublicLatest,
  type PublicProductList,
  type PublicProductQuery,
  isPublicGallery,
  isPublicLatest,
  isPublicProductList,
  isPublicSearchResult,
  isPublicValues,
  PUBLIC_SEARCH_PATH,
  type PublicSearchRequest,
  type PublicSearchResult,
  publicProductQuery,
  publicOverlayUrl,
  publicPixelUrl,
  publicTilesManifestUrl,
  publicValuesUrl,
  type PublicValues,
} from './publicGallery';
import {
  isOrbitalDeleted,
  isOrbitalElements,
  isOrbitalOverview,
  isOrbitalPosition,
  isMagneticModelState,
  isOrbitalRefreshReport,
  isOrbitalUploadResult,
  isPassPrediction,
  isAlignmentPhone,
  isStationCertificate,
  isPointing,
  isSatelliteOfferAnswer,
  isAnimationCapabilities,
  isAnimationExportCancelled,
  isAnimationExportJob,
  isApiErrorBody,
  isAuthSession,
  isRevokedSessions,
  isSessionList,
  isUserCreated,
  isUserList,
  isLogsPage,
  isNoContent,
  isSignedIn,
  isConfigDocument,
  isConfigSaved,
  isConfigSchema,
  isConfigValidation,
  isMonitorHistory,
  isMonitorSnapshot,
  isPipelineDetail,
  isPipelineList,
  isSdrCapabilitiesAnswer,
  isSdrRemoteTest,
  isSdrDeviceDetail,
  isSdrDeviceStatus,
  isAlignmentDeleted,
  isAlignmentEntryBody,
  isAlignmentAssistant,
  isAlignmentAssistantCleared,
  isAlignmentLog,
  isAlignmentSignal,
  isSignalQualityInfo,
  isSpectrumInfo,
  isSdrDeviceList,
  isSdrRescan,
  isPlatformReport,
  isPluginDetail,
  isPluginList,
  isLatestProducts,
  isProductSeries,
  isProductCatalog,
  isProductDetail,
  isProductHistory,
  isReceptionDetail,
  isReceptionFacets,
  isReceptionSettingChanges,
  isQualityMeasurements,
  isQualitySeriesAnswer,
  isReceptionList,
  isProductCoverage,
  isProductExports,
  isProductMetadata,
  isProductPixel,
  isProductFacets,
  isProductList,
  isProductNeighbors,
  isTilesManifest,
  isRestartAccepted,
  isRestartCapability,
  isSatelliteList,
  isSatelliteProfileView,
  isSatelliteSelected,
  isSystemInfo,
} from './guards';
import type {
  MagneticModelState,
  OrbitalElements,
  OrbitalOverview,
  OrbitalPosition,
  OrbitalRefreshReport,
  OrbitalUploadRequest,
  OrbitalUploadResult,
  PassPrediction,
  PassQuery,
  Pointing,
  SatelliteOfferAnswer,
  PointingQuery,
  AnimationCapabilities,
  AnimationCompositionRequest,
  AnimationExportCancelled,
  AnimationExportJob,
  AnimationExportRequest,
  AuthSession,
  ConfigDocument,
  ConfigSaved,
  ConfigSchema,
  ConfigValidation,
  MonitorHistory,
  MonitorSnapshot,
  PipelineCommand,
  PipelineDetail,
  PipelineList,
  PipelineParameterChange,
  AlignmentEntry,
  AlignmentEntryRequest,
  AlignmentAssistant,
  AlignmentAssistantRequest,
  AlignmentLog,
  AlignmentSignal,
  SdrCapabilitiesAnswer,
  SdrRemoteTest,
  SdrDeviceList,
  SdrRescan,
  SdrDeviceStatus,
  SdrSettingsRequest,
  SpectrumConfig,
  SignalQualityInfo,
  QualityBandRequest,
  SpectrumInfo,
  PlatformReport,
  PluginDetail,
  PluginList,
  ProductDetail,
  ProductHistory,
  ProductCoverage,
  ProductExports,
  ProductMetadata,
  ProductPixel,
  LatestProducts,
  ProductSeries,
  SeriesQuery,
  ProductCatalog,
  ProductFacets,
  ProductFilters,
  ProductList,
  ReceptionDetail,
  ReceptionFacets,
  ReceptionSettingChanges,
  ReceptionSettingChangesQuery,
  QualityMeasurements,
  QualitySeriesAnswer,
  QualitySeriesQuery,
  ReceptionList,
  ReceptionQuery,
  ProductQuery,
  ProductNeighbors,
  TilesManifest,
  RestartCapability,
  SatelliteList,
  SatelliteProfileView,
  SatelliteSelected,
  NewUserRequest,
  PasswordChangeRequest,
  RevokedSessions,
  SessionList,
  SetupRequest,
  UserList,
  UserRole,
  UserSummary,
  SignedIn,
  SignInRequest,
  SystemInfo,
  FrontendReport,
  LogsPage,
  LogsQuery,
} from './types';

/** The filters of a product query as query parameters: a criterion with several values repeats its name. */
export function productQueryParams(query: ProductFilters & { readonly media?: 'image' | 'other' }): URLSearchParams {
  const params = new URLSearchParams();
  if (query.media !== undefined) params.set('media', query.media);
  for (const key of ['satellite', 'channel', 'region', 'type', 'format', 'status', 'rule'] as const) {
    for (const value of query[key] ?? []) params.append(key, value);
  }
  for (const key of ['from', 'to', 'timeFrom', 'timeTo'] as const) {
    const value = query[key];
    if (value !== undefined) params.set(key, value);
  }
  return params;
}

/** Every API path starts with this prefix (`docs/architecture/api-conventions.md#paths-and-versioning`). */
export const API_PREFIX = '/api/v1';

/** Longest wait for a complete answer, in milliseconds. */
export const DEFAULT_TIMEOUT_MS = 15_000;

export type HttpMethod = 'GET' | 'POST' | 'PUT' | 'PATCH' | 'DELETE';

export interface RequestOptions {
  /** Default `GET`. */
  method?: HttpMethod;
  /** Sent as JSON (`application/json`). */
  body?: unknown;
  /** Sent as is, instead of `body`: a file upload (task 030), with its `contentType`. */
  rawBody?: Blob;
  /** The type of `rawBody`; `application/octet-stream` by default. */
  contentType?: string;
  /** Cancels the request; the client then throws an `aborted` error. */
  signal?: AbortSignal;
  /** Overrides the default time limit. */
  timeoutMs?: number;
  /** Extra headers, for example `If-Match`. */
  headers?: Record<string, string>;
}

export interface ApiClientOptions {
  /** Origin of the backend; empty (the default) means the origin of the page. */
  baseUrl?: string;
  /** Time limit of every request, unless the request overrides it. */
  timeoutMs?: number;
  /** The `fetch` function; the browser's by default. */
  fetch?: typeof fetch;
  /**
   * Called when a request answers `401 auth.not_authenticated`: the session ended or never existed
   * while authentication is active. The error is still thrown to the caller.
   */
  onNotAuthenticated?: (error: ApiClientError) => void;
  /**
   * Called when a request answers `429 api.rate_limited` (task 121), with the wait the server
   * asked for. A `GET` is then tried once more after that wait; any other method is not.
   */
  onRateLimited?: (retryAfterSeconds: number) => void;
  /** Waits before the single retry of a rate-limited read; `setTimeout` by default (tests). */
  sleep?: (ms: number, signal?: AbortSignal) => Promise<void>;
}

/** The code of the answer to a request that needs a session and carried none (task 116). */
export const NOT_AUTHENTICATED_CODE = 'auth.not_authenticated';

/** The code of a request refused by the request rate limit of the server (task 121). */
export const RATE_LIMITED_CODE = 'api.rate_limited';

/** The longest wait before the retry of a rate-limited read, in seconds. */
export const MAX_RATE_LIMIT_WAIT_SECONDS = 60;

/** The wait before the retry of a rate-limited read: the server's, spread by up to one second. */
/** The query string of `GET /api/v1/antenna/passes` (with its `?`), empty when nothing is asked. */
export function passQueryString(query: PassQuery | undefined): string {
  const parts: string[] = [];
  for (const id of query?.satellites ?? []) parts.push(`satellite=${encodeURIComponent(id)}`);
  if (query?.from !== undefined) parts.push(`from=${encodeURIComponent(query.from)}`);
  if (query?.hours !== undefined) parts.push(`hours=${String(query.hours)}`);
  if (query?.minElevation !== undefined) parts.push(`minElevation=${String(query.minElevation)}`);
  if (query?.frequencyHz !== undefined) parts.push(`frequencyHz=${String(query.frequencyHz)}`);
  return parts.length === 0 ? '' : `?${parts.join('&')}`;
}

export function rateLimitWaitMs(retryAfterSeconds: number | null, random: () => number = Math.random): number {
  const seconds = Math.min(Math.max(retryAfterSeconds ?? 1, 1), MAX_RATE_LIMIT_WAIT_SECONDS);
  return seconds * 1000 + Math.floor(random() * 1000);
}

function defaultSleep(ms: number, signal?: AbortSignal): Promise<void> {
  return new Promise((resolve) => {
    const timer = setTimeout(done, ms);
    function done() {
      signal?.removeEventListener('abort', done);
      clearTimeout(timer);
      resolve();
    }
    signal?.addEventListener('abort', done, { once: true });
  });
}

/** A client of the Web API. All requests of the interface go through one. */
export interface ApiClient {
  /**
   * Sends a request and returns the parsed JSON body, typed by the caller.
   * `accept` checks the shape; a body that fails it is a `malformed` error.
   * @throws ApiClientError for every failure.
   */
  request: <T>(
    path: string,
    accept: (body: unknown) => body is T,
    options?: RequestOptions,
  ) => Promise<T>;
  /** `GET /api/v1/auth/session` (public): whether authentication is active and who is signed in. */
  getSession: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AuthSession>;
  /**
   * `POST /api/v1/auth/sign-in` (public): on success the server sets the session cookie, which the
   * client never reads. `auth.sign_in_failed` (401) is the one answer for every wrong credential,
   * `auth.invalid_request` (400, with `fields`) an empty or over-long value, `auth.busy` and
   * `auth.unavailable` (503) a server that cannot check now.
   */
  signIn: (credentials: SignInRequest, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SignedIn>;
  /**
   * `POST /api/v1/auth/setup` (public, task 173): creates the first administrator and signs it in
   * (the session cookie is set). `auth.setup_code_invalid` (403) for a missing, wrong or expired
   * code, `auth.setup_closed` (409) once an administrator exists, `auth.password_policy` and
   * `auth.invalid_user_name` (400) for a value the rules refuse.
   */
  setupAdministrator: (request: SetupRequest, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SignedIn>;
  /** `GET /api/v1/users` (`administration.view`). */
  getUsers: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<UserList>;
  /** `POST /api/v1/users` (`users.manage`): 201 with the user; `auth.user_exists` (409), `auth.password_policy`. */
  createUser: (request: NewUserRequest, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<UserSummary>;
  /** `PUT /api/v1/users/{id}/role` (204): ends every session of the user; `auth.last_administrator` (409). */
  setUserRole: (id: number, role: UserRole, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /** `PUT /api/v1/users/{id}/enabled` (204): disabling ends every session; `auth.last_administrator` (409). */
  setUserEnabled: (id: number, enabled: boolean, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /** `PUT /api/v1/users/{id}/password` (204): a reset; the user must choose a new password at the next sign-in. */
  resetUserPassword: (id: number, password: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /** `DELETE /api/v1/users/{id}` (204); `auth.last_administrator` (409). */
  deleteUser: (id: number, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /** `DELETE /api/v1/users/{id}/sessions`: ends every session of one user. */
  revokeUserSessions: (id: number, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<RevokedSessions>;
  /** `GET /api/v1/sessions` (`administration.view`): the live sessions. */
  getSessions: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SessionList>;
  /** `DELETE /api/v1/sessions/{id}` (204): revokes one session; `auth.session_not_found` (404) when it ended already. */
  revokeSession: (id: number, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /** `DELETE /api/v1/sessions`: revokes every session except the caller's own. */
  revokeOtherSessions: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<RevokedSessions>;
  /** `POST /api/v1/auth/sign-out` (204): ends the session on the server and clears the cookie. */
  signOut: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /**
   * `POST /api/v1/auth/sign-out-everywhere` (204, task 118): ends every session of the signed-in
   * user, this one included, and clears the cookie.
   */
  signOutEverywhere: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /**
   * `PUT /api/v1/auth/password` (204): changes the password of the signed-in user.
   * `auth.current_password_incorrect` (400, field `currentPassword`), `auth.password_policy` (400,
   * field `newPassword`), `auth.not_authenticated` (401).
   */
  changePassword: (
    change: PasswordChangeRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<null>;
  /** `GET /api/v1/system/info`. */
  getSystemInfo: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SystemInfo>;
  /** `GET /api/v1/monitor/snapshot`. */
  getMonitorSnapshot: (
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<MonitorSnapshot>;
  /** `GET /api/v1/metrics/series` (task 406): the series the station keeps, with unit, kind and thresholds. */
  getMetricsSeries: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SeriesList>;
  /** `GET /api/v1/metrics/history` (task 406): the points of 1 to 24 series for a range. */
  getMetricsHistory: (query: HistoryQuery, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<HistoryAnswer>;
  /** `GET /api/v1/config`. */
  getConfig: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<ConfigDocument>;
  /** `GET /api/v1/config/schema`. */
  getConfigSchema: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<ConfigSchema>;
  /** `POST /api/v1/config/validate`: a dry run of a candidate section. */
  validateConfigSection: (
    section: string,
    values: Record<string, unknown>,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ConfigValidation>;
  /** `PUT /api/v1/config/sections/{section}` with `If-Match: "<revision>"`. */
  saveConfigSection: (
    section: string,
    values: Record<string, unknown>,
    revision: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ConfigSaved>;
  /** `GET /api/v1/system/platform`: the platform and its performance profile. */
  getPlatform: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PlatformReport>;
  /** `GET /api/v1/system/restart`. */
  getRestartCapability: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<RestartCapability>;
  /** `POST /api/v1/system/restart`, after the operator confirmed. */
  requestRestart: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<{ restarting: boolean }>;
  /** `GET /api/v1/satellites`. */
  getSatellites: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SatelliteList>;
  /** `GET /api/v1/satellites/{id}`. */
  getSatellite: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SatelliteProfileView>;
  /** `PUT /api/v1/satellites/selection/{pipeline}` with `If-Match: "<revision>"`. */
  selectSatellite: (
    pipelineId: string,
    profileId: string,
    revision: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SatelliteSelected>;
  /** `GET /api/v1/products`: one page of the indexed products, newest first. */
  getProducts: (
    query: ProductQuery,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductList>;
  /**
   * `GET /api/v1/products/facets`: the values of each criterion present in the index, with their counts
   * under the other filters, and the earliest and latest times (task 092).
   */
  /** `GET /api/v1/public/gallery` (task 274): the description of the public gallery; `404 public.not_found` while it is off. */
  getPublicGallery: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PublicGallery>;
  /** `GET /api/v1/public/gallery/latest`: the newest image of each published product. */
  getPublicLatest: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PublicLatest>;
  /** `GET /api/v1/public/gallery/products`: the published images, newest first. */
  getPublicProducts: (
    query: PublicProductQuery,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<PublicProductList>;
  /** `POST /api/v1/public/gallery/search` (task 393): the published images and animations that match a composite filter. */
  searchPublicGallery: (
    request: PublicSearchRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<PublicSearchResult>;
  /** `GET /api/v1/public/gallery/products/{id}/tiles`: the manifest of the zoom tiles of a published image. */
  getPublicTilesManifest: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<TilesManifest>;
  /** `GET /api/v1/public/gallery/products/{id}/overlay`: the map layers of a published image. */
  getPublicOverlay: (
    id: string,
    layers: readonly MapLayerId[],
    gridStep: number,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<MapOverlay>;
  /** `GET /api/v1/public/gallery/products/{id}/pixel`: the value and position under a pixel of a published image. */
  getPublicPixel: (
    id: string,
    x: number,
    y: number,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductPixel>;
  /** `GET /api/v1/public/gallery/products/{id}/values`: the calibration of the values of a published image. */
  getPublicValues: (id: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PublicValues>;
  getProductFacets: (
    filters: ProductFilters & { readonly media?: 'image' | 'other' },
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductFacets>;
  /**
   * `GET /api/v1/catalog`: per satellite, the product kinds and channels with their descriptions, the
   * number of indexed products and the latest product time (task 218).
   */
  getCatalog: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<ProductCatalog>;
  /**
   * `GET /api/v1/products/latest?satellite=<id>`: the newest image of every product kind, channel and
   * region of one satellite (task 220); `satellite.unknown_profile` (404) for an unknown satellite.
   */
  getLatestProducts: (
    satellite: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<LatestProducts>;
  /**
   * `GET /api/v1/products/series`: the frames of one product in a time range, oldest first, and the
   * gaps between them (task 221); `image.invalid_query` (400) for a range that is not valid.
   */
  getProductSeries: (
    query: SeriesQuery,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductSeries>;
  /** `GET /api/v1/animations/capabilities`: the animation formats the server can make and its limits (task 222). */
  getAnimationCapabilities: (
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AnimationCapabilities>;
  /**
   * `POST /api/v1/animations/exports` (202): queues the export of a series as an animation.
   * `image.invalid_export` (400), `image.export_unsupported` (422), `image.export_busy` (429).
   */
  createAnimationExport: (
    body: AnimationExportRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AnimationExportJob>;
  /**
   * `POST /api/v1/animations/compositions` (202): queues a multi-panel animation, a transition animation or a
   * contact sheet (task 250); the job is read and stopped like an export. `image.invalid_export` (400, the member
   * at fault in `fields`), `image.export_unsupported` (422), `image.export_busy` (429).
   */
  createAnimationComposition: (
    body: AnimationCompositionRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AnimationExportJob>;
  /** `GET /api/v1/animations/exports/{id}`: one export job; `image.export_not_found` (404). */
  getAnimationExport: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AnimationExportJob>;
  /** `DELETE /api/v1/animations/exports/{id}`: stops a queued job or asks a running one to stop. */
  cancelAnimationExport: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AnimationExportCancelled>;
  /** `GET /api/v1/products/{id}`: one product, or `image.product_not_found` (404). */
  getProduct: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductDetail>;
  /**
   * `GET /api/v1/products/{id}/neighbors`: the products before and after this one in the listing the
   * `listing` parameters (filters and sort of the product list, no paging) describe.
   * `image.not_in_listing` (404) when the product is not part of it.
   */
  getProductNeighbors: (
    id: string,
    listing: URLSearchParams,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductNeighbors>;
  /** `GET /api/v1/products/{id}/metadata`: everything recorded about a product (task 093). */
  getProductMetadata: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductMetadata>;
  /**
   * `GET /api/v1/products/{id}/pixel`: the count of the pixel at column `x`, line `y` of the original,
   * as transmitted (task 244). `image.pixel_out_of_range` (400) and `image.pixel_unavailable` (422).
   */
  getProductPixel: (
    id: string,
    x: number,
    y: number,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductPixel>;
  /** `GET /api/v1/products/{id}/coverage`: which parts of an image were received (task 094). */
  getProductCoverage: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductCoverage>;
  /** `GET /api/v1/products/{id}/exports`: the original and the derived versions that can be downloaded (task 095). */
  getProductExports: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductExports>;
  /** `GET /api/v1/products/{id}/history`: a page of what happened to a product, newest first (task 093). */
  getProductHistory: (
    id: string,
    page?: { readonly limit?: number; readonly offset?: number },
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductHistory>;
  /** `GET /api/v1/receptions`: one page of the reception history, newest first by default (task 170). */
  getReceptions: (
    query: ReceptionQuery,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ReceptionList>;
  /** `GET /api/v1/quality/measurements` (task 226): the stored names with unit and provenance. */
  getQualityMeasurements: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<QualityMeasurements>;
  /** `GET /api/v1/quality/series` (task 226): per-minute aggregates, downsampled by the server to `maxPoints`. */
  getQualitySeries: (
    query: QualitySeriesQuery,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<QualitySeriesAnswer>;
  /** `GET /api/v1/receptions/facets`: the satellites and the pipelines that appear in the history. */
  getReceptionFacets: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<ReceptionFacets>;
  /** `GET /api/v1/receptions/setting-changes` (task 262): the gain, AGC and Bias-T recorded with the receptions. */
  getReceptionSettingChanges: (
    query: ReceptionSettingChangesQuery,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ReceptionSettingChanges>;
  /** `GET /api/v1/receptions/{id}`: one reception with its statistics; `reception.not_found` (404). */
  getReception: (id: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<ReceptionDetail>;
  /** `GET /api/v1/receptions/{id}/products`: the products of a reception, in the shape of the product list. */
  getReceptionProducts: (
    id: string,
    page: { readonly limit: number; readonly offset: number },
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<ProductList>;
  /** `GET /api/v1/products/{id}/tiles`: the manifest of the tile pyramid of an image. */
  getTilesManifest: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<TilesManifest>;
  /** `GET /api/v1/plugins`. */
  getPlugins: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PluginList>;
  /** `GET /api/v1/plugins/{id}`. */
  getPlugin: (id: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PluginDetail>;
  /** `GET /api/v1/sdr/devices`: the detected devices, and the configured ones that are not detected. */
  getSdrDevices: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SdrDeviceList>;
  /** `POST /api/v1/sdr/devices/rescan`: scans now and returns the list. */
  rescanSdrDevices: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SdrRescan>;
  /** `GET /api/v1/sdr/devices/{id}/capabilities`: what was read, never opening the device. */
  getSdrCapabilities: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrCapabilitiesAnswer>;
  /** `POST /api/v1/sdr/devices/{id}/probe`: reads the capabilities of a free device. */
  probeSdrDevice: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrCapabilitiesAnswer>;
  /**
   * `POST /api/v1/sdr/remote-sources/{id}/test`: opens a configured remote source once and reports what the server
   * greets with, or why it cannot be reached (administrator only).
   */
  testRemoteSource: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrRemoteTest>;
  /** `GET /api/v1/sdr/devices/{id}/status`: the state and the applied settings of a device. */
  getSdrDeviceStatus: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrDeviceStatus>;
  /** `POST /api/v1/sdr/devices/{id}/connect`: opens the device; answers with its status. */
  connectSdrDevice: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrDeviceStatus>;
  /** `POST /api/v1/sdr/devices/{id}/disconnect`: stops the stream and releases the device; answers with its status. */
  disconnectSdrDevice: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrDeviceStatus>;
  /** `PUT /api/v1/sdr/devices/{id}/settings`: changes settings of the open device. */
  changeSdrSettings: (
    id: string,
    changes: SdrSettingsRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SdrDeviceStatus>;
  /** `GET /api/v1/sdr/devices/{id}/spectrum`: the FFT configuration, its limits and the tap's state. */
  getSpectrum: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SpectrumInfo>;
  /** `PUT /api/v1/sdr/devices/{id}/spectrum`: changes the FFT size, window or rate. */
  changeSpectrum: (
    id: string,
    changes: Partial<SpectrumConfig>,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SpectrumInfo>;
  /** `GET /api/v1/antenna/alignment/signal`: the spectrum estimate and the decoder metrics, each labelled (task 114). */
  getAlignmentSignal: (
    device: string | null,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AlignmentSignal>;
  /** `GET /api/v1/antenna/alignment/log`: the recorded readings, newest first. */
  getAlignmentLog: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlignmentLog>;
  /** `POST /api/v1/antenna/alignment/log`: records the positions entered with the readings the server reads now. */
  recordAlignment: (
    entry: AlignmentEntryRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AlignmentEntry>;
  /** `GET /api/v1/antenna/alignment/assistant`: the session of the alignment assistant, or none (task 115). */
  getAlignmentAssistant: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlignmentAssistant>;
  /** `PUT /api/v1/antenna/alignment/assistant`: stores the step and the satellite; starts the session when there is none. */
  putAlignmentAssistant: (
    state: AlignmentAssistantRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<AlignmentAssistant>;
  /** `DELETE /api/v1/antenna/alignment/assistant`: forgets the session. */
  clearAlignmentAssistant: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<{ cleared: boolean }>;
  /** `DELETE /api/v1/antenna/alignment/log/{id}`: removes an entry. */
  deleteAlignmentEntry: (id: number, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<{ deleted: number }>;
  /** `GET /api/v1/antenna/orbital`: the fetch settings and state, and the orbital elements of each tracked satellite (task 110). */
  getOrbital: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<OrbitalOverview>;
  /** `GET /api/v1/antenna/magnetic-model`: the World Magnetic Model kept by the station. */
  getMagneticModel: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<MagneticModelState>;
  /** `POST /api/v1/antenna/magnetic-model/update`: downloads the model from NOAA now. */
  updateMagneticModel: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<MagneticModelState>;
  /** `POST /api/v1/antenna/orbital/refresh`: fetches the elements from the configured sources now. */
  refreshOrbital: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<OrbitalRefreshReport>;
  /** `POST /api/v1/antenna/orbital/upload`: stores the elements of a file, with no network. */
  uploadOrbital: (
    upload: OrbitalUploadRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<OrbitalUploadResult>;
  /** `GET /api/v1/antenna/orbital/{noradId}`: the stored elements of one satellite. */
  getOrbitalElements: (noradId: number, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<OrbitalElements>;
  /** `DELETE /api/v1/antenna/orbital/{noradId}`: removes the stored elements. */
  deleteOrbital: (noradId: number, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<{ noradId: number }>;
  /** `GET /api/v1/antenna/orbital/{noradId}/position`: the position now, or at `at` (UTC, `YYYY-MM-DDTHH:MM:SSZ`). */
  getOrbitalPosition: (
    noradId: number,
    at?: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<OrbitalPosition>;
  /** `GET /api/v1/antenna/alignment/phone`: whether a phone has the alignment of the Simple mode open now. */
  getAlignmentPhone: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<{ readonly connected: boolean }>;
  /** `GET /api/v1/system/certificate`: how the station itself speaks HTTPS; `off` also behind a proxy that does it. */
  getStationCertificate: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<{ readonly https: 'off' | 'files' | 'generated'; readonly phonePort?: number | null }>;
  /** `POST /api/v1/antenna/alignment/phone` (204): this phone has it open. Repeated every few seconds. */
  sayPhoneIsAligning: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<null>;
  /** `GET /api/v1/antenna/pointing`: the azimuth, elevation, range and skew to point the registered antenna at a satellite (task 113). */
  /** The satellites that can be received from the registered place, why not the others, and the best one. */
  getSatelliteOffer: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<SatelliteOfferAnswer>;
  getPointing: (query?: PointingQuery, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<Pointing>;
  /** `GET /api/v1/antenna/passes`: the predicted passes of the tracked satellites over the registered station (task 208). */
  getPasses: (query?: PassQuery, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PassPrediction>;
  /** `GET /api/v1/sdr/devices/{id}/signal-quality`: the selected band, the thresholds and the latest measurement. */
  getSignalQuality: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SignalQualityInfo>;
  /** `PUT /api/v1/sdr/devices/{id}/signal-quality`: selects the band to measure. */
  setQualityBand: (
    id: string,
    band: QualityBandRequest,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SignalQualityInfo>;
  /** `DELETE /api/v1/sdr/devices/{id}/signal-quality`: stops measuring. */
  clearQualityBand: (
    id: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<SignalQualityInfo>;
  /** `GET /api/v1/pipelines`. */
  getPipelines: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PipelineList>;
  /** `GET /api/v1/pipelines/{name}`. */
  getPipeline: (name: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<PipelineDetail>;
  /** `POST /api/v1/pipelines/{name}/{start|stop|restart}`: the detail after the command. */
  commandPipeline: (
    name: string,
    command: PipelineCommand,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<PipelineDetail>;
  /** `PUT /api/v1/pipelines/{name}/parameters`: the detail after the change. */
  changePipelineParameters: (
    name: string,
    changes: readonly PipelineParameterChange[],
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<PipelineDetail>;
  /** `GET /api/v1/monitor/history/{name}`. */
  getMonitorHistory: (
    name: string,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<MonitorHistory>;
  /** `GET /api/v1/logs`: a page of the history, newest first (task 156). */
  getLogs: (query: LogsQuery, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<LogsPage>;
  /** `GET /api/v1/alerts`: a page of the alert history, last raised first (task 316). */
  getAlerts: (query: AlertsQuery, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertsPage>;
  /** `GET /api/v1/alerts/rules`: the rules and noise settings in effect (task 317). */
  getAlertRules: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertRules>;
  /** `POST /api/v1/alerts/{id}/acknowledge`: records the signed-in user and the time (task 316). */
  acknowledgeAlert: (id: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertAcknowledged>;
  /** `GET /api/v1/alerts/channels`: what each delivery channel did (task 318). */
  getAlertChannels: (options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertChannels>;
  /** `POST /api/v1/alerts/channels/{channel}/test`: one test message; the answer waits for the server of the channel. */
  testAlertChannel: (channel: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertDeliveryOutcome>;
  /** `PUT /api/v1/alerts/channels/{channel}/secret`: write-only. */
  setAlertChannelSecret: (channel: string, secret: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertChannelSecret>;
  /** `DELETE /api/v1/alerts/channels/{channel}/secret`. */
  removeAlertChannelSecret: (channel: string, options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>) => Promise<AlertChannelSecret>;
  /** `POST /api/v1/logs/frontend`: reports an error of the interface; `null` when accepted. */
  reportFrontendError: (
    report: FrontendReport,
    options?: Pick<RequestOptions, 'signal' | 'timeoutMs'>,
  ) => Promise<null>;
}

export function createApiClient(options: ApiClientOptions = {}): ApiClient {
  const baseUrl = options.baseUrl ?? '';
  const defaultTimeout = options.timeoutMs ?? DEFAULT_TIMEOUT_MS;

  /**
   * One request; a read refused by the rate limit is tried once more after the wait the server
   * asked for (never more, so a refusal never becomes a storm). Other methods are not retried.
   */
  async function request<T>(
    path: string,
    accept: (body: unknown) => body is T,
    requestOptions: RequestOptions = {},
  ): Promise<T> {
    try {
      return await attempt(path, accept, requestOptions);
    } catch (error) {
      if (!(error instanceof ApiClientError) || error.code !== RATE_LIMITED_CODE) throw error;
      options.onRateLimited?.(error.retryAfterSeconds ?? 1);
      const method = requestOptions.method ?? 'GET';
      const { signal } = requestOptions;
      const aborted = () => signal?.aborted === true;
      if (method !== 'GET' || aborted()) throw error;
      await (options.sleep ?? defaultSleep)(rateLimitWaitMs(error.retryAfterSeconds), signal);
      if (aborted()) throw error;
      return attempt(path, accept, requestOptions);
    }
  }

  async function attempt<T>(
    path: string,
    accept: (body: unknown) => body is T,
    requestOptions: RequestOptions,
  ): Promise<T> {
    if (!path.startsWith(`${API_PREFIX}/`)) {
      throw new TypeError(`API paths start with ${API_PREFIX}/`);
    }
    const {
      method = 'GET',
      body,
      rawBody,
      contentType,
      signal,
      timeoutMs = defaultTimeout,
      headers: extra,
    } = requestOptions;
    const controller = new AbortController();
    let timedOut = false;
    const timer = setTimeout(() => {
      timedOut = true;
      controller.abort();
    }, timeoutMs);
    const cancel = () => {
      controller.abort();
    };
    if (signal?.aborted === true) {
      cancel();
    } else {
      signal?.addEventListener('abort', cancel, { once: true });
    }

    try {
      const headers: Record<string, string> = { Accept: 'application/json', ...extra };
      const init: RequestInit = {
        method,
        headers,
        cache: 'no-store',
        credentials: 'same-origin',
        signal: controller.signal,
      };
      if (rawBody !== undefined) {
        headers['Content-Type'] = contentType ?? 'application/octet-stream';
        init.body = rawBody;
      } else if (body !== undefined) {
        headers['Content-Type'] = 'application/json';
        init.body = JSON.stringify(body);
      }
      const fetchFn = options.fetch ?? fetch;
      let response: Response;
      let text: string;
      try {
        response = await fetchFn(`${baseUrl}${path}`, init);
        text = await response.text();
      } catch (cause) {
        throw interrupted(cause, timedOut, signal);
      }
      try {
        return interpret(response, text, accept);
      } catch (error) {
        if (error instanceof ApiClientError && error.status === 401 && error.code === NOT_AUTHENTICATED_CODE) {
          options.onNotAuthenticated?.(error);
        }
        throw error;
      }
    } finally {
      clearTimeout(timer);
      signal?.removeEventListener('abort', cancel);
    }
  }

  return {
    request,
    getSession: (requestOptions) => request('/api/v1/auth/session', isAuthSession, requestOptions),
    signIn: (credentials, requestOptions) =>
      request('/api/v1/auth/sign-in', isSignedIn, {
        ...requestOptions,
        method: 'POST',
        // Only the two members of the contract: the server refuses unknown fields.
        body: { userName: credentials.userName, password: credentials.password },
      }),
    setupAdministrator: (setup, requestOptions) =>
      request('/api/v1/auth/setup', isSignedIn, {
        ...requestOptions,
        method: 'POST',
        body: {
          userName: setup.userName,
          password: setup.password,
          ...(setup.setupCode === undefined || setup.setupCode === '' ? {} : { setupCode: setup.setupCode }),
        },
      }),
    getUsers: (requestOptions) => request('/api/v1/users', isUserList, requestOptions),
    createUser: (user, requestOptions) =>
      request('/api/v1/users', isUserCreated, {
        ...requestOptions,
        method: 'POST',
        body: {
          userName: user.userName,
          role: user.role,
          password: user.password,
          mustChangePassword: user.mustChangePassword,
        },
      }),
    setUserRole: (id, role, requestOptions) =>
      request(`/api/v1/users/${String(id)}/role`, isNoContent, { ...requestOptions, method: 'PUT', body: { role } }),
    setUserEnabled: (id, enabled, requestOptions) =>
      request(`/api/v1/users/${String(id)}/enabled`, isNoContent, { ...requestOptions, method: 'PUT', body: { enabled } }),
    resetUserPassword: (id, password, requestOptions) =>
      request(`/api/v1/users/${String(id)}/password`, isNoContent, { ...requestOptions, method: 'PUT', body: { password } }),
    deleteUser: (id, requestOptions) =>
      request(`/api/v1/users/${String(id)}`, isNoContent, { ...requestOptions, method: 'DELETE' }),
    revokeUserSessions: (id, requestOptions) =>
      request(`/api/v1/users/${String(id)}/sessions`, isRevokedSessions, { ...requestOptions, method: 'DELETE' }),
    getSessions: (requestOptions) => request('/api/v1/sessions', isSessionList, requestOptions),
    revokeSession: (id, requestOptions) =>
      request(`/api/v1/sessions/${String(id)}`, isNoContent, { ...requestOptions, method: 'DELETE' }),
    revokeOtherSessions: (requestOptions) =>
      request('/api/v1/sessions', isRevokedSessions, { ...requestOptions, method: 'DELETE' }),
    signOut: (requestOptions) =>
      request('/api/v1/auth/sign-out', isNoContent, { ...requestOptions, method: 'POST', body: {} }),
    signOutEverywhere: (requestOptions) =>
      request('/api/v1/auth/sign-out-everywhere', isNoContent, { ...requestOptions, method: 'POST', body: {} }),
    changePassword: (change, requestOptions) =>
      request('/api/v1/auth/password', isNoContent, {
        ...requestOptions,
        method: 'PUT',
        body: { currentPassword: change.currentPassword, newPassword: change.newPassword },
      }),
    getSystemInfo: (requestOptions) => request('/api/v1/system/info', isSystemInfo, requestOptions),
    getConfig: (requestOptions) => request('/api/v1/config', isConfigDocument, requestOptions),
    getConfigSchema: (requestOptions) =>
      request('/api/v1/config/schema', isConfigSchema, requestOptions),
    validateConfigSection: (section, values, requestOptions) =>
      request('/api/v1/config/validate', isConfigValidation, {
        ...requestOptions,
        method: 'POST',
        body: { section, values },
      }),
    saveConfigSection: (section, values, revision, requestOptions) =>
      request(`/api/v1/config/sections/${encodeURIComponent(section)}`, isConfigSaved, {
        ...requestOptions,
        method: 'PUT',
        body: values,
        headers: { 'If-Match': `"${revision}"` },
      }),
    getPlatform: (requestOptions) => request('/api/v1/system/platform', isPlatformReport, requestOptions),
    getRestartCapability: (requestOptions) =>
      request('/api/v1/system/restart', isRestartCapability, requestOptions),
    requestRestart: (requestOptions) =>
      request('/api/v1/system/restart', isRestartAccepted, {
        ...requestOptions,
        method: 'POST',
        body: { confirm: true },
      }),
    getSatellites: (requestOptions) => request('/api/v1/satellites', isSatelliteList, requestOptions),
    getSatellite: (id, requestOptions) =>
      request(`/api/v1/satellites/${encodeURIComponent(id)}`, isSatelliteProfileView, requestOptions),
    selectSatellite: (pipelineId, profileId, revision, requestOptions) =>
      request(`/api/v1/satellites/selection/${encodeURIComponent(pipelineId)}`, isSatelliteSelected, {
        ...requestOptions,
        method: 'PUT',
        body: { profileId },
        headers: { 'If-Match': `"${revision}"` },
      }),
    getProducts: (query, requestOptions) => {
      const params = productQueryParams(query);
      params.set('limit', String(query.limit));
      params.set('offset', String(query.offset));
      if (query.sort !== undefined) params.set('sort', query.sort);
      if (query.order !== undefined) params.set('order', query.order);
      if (query.group !== undefined) params.set('group', query.group);
      return request(`/api/v1/products?${params.toString()}`, isProductList, requestOptions);
    },
    getPublicGallery: (requestOptions) => request(PUBLIC_GALLERY_PATH, isPublicGallery, requestOptions),
    getPublicLatest: (requestOptions) => request(`${PUBLIC_GALLERY_PATH}/latest`, isPublicLatest, requestOptions),
    getPublicProducts: (query, requestOptions) => {
      const text = publicProductQuery(query);
      return request(`${PUBLIC_GALLERY_PATH}/products${text === '' ? '' : `?${text}`}`, isPublicProductList, requestOptions);
    },
    searchPublicGallery: (body, requestOptions) =>
      request(PUBLIC_SEARCH_PATH, isPublicSearchResult, { ...requestOptions, method: 'POST', body }),
    getPublicTilesManifest: (id, requestOptions) => request(publicTilesManifestUrl(id), isTilesManifest, requestOptions),
    getPublicOverlay: (id, layers, gridStep, requestOptions) =>
      request(publicOverlayUrl(id, layers, gridStep), isMapOverlay, requestOptions),
    getPublicPixel: (id, x, y, requestOptions) => request(publicPixelUrl(id, x, y), isProductPixel, requestOptions),
    getPublicValues: (id, requestOptions) => request(publicValuesUrl(id), isPublicValues, requestOptions),
    getProductFacets: (filters, requestOptions) => {
      const query = productQueryParams(filters).toString();
      return request(`/api/v1/products/facets${query === '' ? '' : `?${query}`}`, isProductFacets, requestOptions);
    },
    getCatalog: (requestOptions) => request('/api/v1/catalog', isProductCatalog, requestOptions),
    getLatestProducts: (satellite, requestOptions) =>
      request(
        `/api/v1/products/latest?satellite=${encodeURIComponent(satellite)}`,
        isLatestProducts,
        requestOptions,
      ),
    getProductSeries: (query, requestOptions) => {
      const parameters = new URLSearchParams({
        satellite: query.satellite,
        productType: query.productType,
        channel: query.channel ?? '',
        region: query.region ?? '',
        from: query.from,
        to: query.to,
      });
      if (query.rule !== undefined && query.rule !== null) parameters.set('rule', query.rule);
      return request(`/api/v1/products/series?${parameters.toString()}`, isProductSeries, requestOptions);
    },
    getAnimationCapabilities: (requestOptions) =>
      request('/api/v1/animations/capabilities', isAnimationCapabilities, requestOptions),
    createAnimationExport: (body, requestOptions) =>
      request('/api/v1/animations/exports', isAnimationExportJob, { ...requestOptions, method: 'POST', body }),
    createAnimationComposition: (body, requestOptions) =>
      request('/api/v1/animations/compositions', isAnimationExportJob, { ...requestOptions, method: 'POST', body }),
    getAnimationExport: (id, requestOptions) =>
      request(`/api/v1/animations/exports/${encodeURIComponent(id)}`, isAnimationExportJob, requestOptions),
    cancelAnimationExport: (id, requestOptions) =>
      request(`/api/v1/animations/exports/${encodeURIComponent(id)}`, isAnimationExportCancelled, {
        ...requestOptions,
        method: 'DELETE',
      }),
    getProduct: (id, requestOptions) =>
      request(`/api/v1/products/${encodeURIComponent(id)}`, isProductDetail, requestOptions),
    getProductNeighbors: (id, listing, requestOptions) => {
      const query = listing.toString();
      return request(
        `/api/v1/products/${encodeURIComponent(id)}/neighbors${query === '' ? '' : `?${query}`}`,
        isProductNeighbors,
        requestOptions,
      );
    },
    getProductMetadata: (id, requestOptions) =>
      request(`/api/v1/products/${encodeURIComponent(id)}/metadata`, isProductMetadata, requestOptions),
    getProductPixel: (id, x, y, requestOptions) =>
      request(
        `/api/v1/products/${encodeURIComponent(id)}/pixel?x=${String(Math.trunc(x))}&y=${String(Math.trunc(y))}`,
        isProductPixel,
        requestOptions,
      ),
    getProductCoverage: (id, requestOptions) =>
      request(`/api/v1/products/${encodeURIComponent(id)}/coverage`, isProductCoverage, requestOptions),
    getProductExports: (id, requestOptions) =>
      request(`/api/v1/products/${encodeURIComponent(id)}/exports`, isProductExports, requestOptions),
    getProductHistory: (id, page, requestOptions) => {
      const params = new URLSearchParams();
      if (page?.limit !== undefined) params.set('limit', String(page.limit));
      if (page?.offset !== undefined) params.set('offset', String(page.offset));
      const query = params.toString();
      return request(
        `/api/v1/products/${encodeURIComponent(id)}/history${query === '' ? '' : `?${query}`}`,
        isProductHistory,
        requestOptions,
      );
    },
    getReceptions: (query, requestOptions) => {
      const params = new URLSearchParams();
      params.set('limit', String(query.limit));
      params.set('offset', String(query.offset));
      if (query.order !== undefined) params.set('order', query.order);
      for (const key of ['satellite', 'pipeline', 'end'] as const) {
        for (const value of query[key] ?? []) params.append(key, value);
      }
      for (const key of ['from', 'to'] as const) {
        const value = query[key];
        if (value !== undefined) params.set(key, value);
      }
      return request(`/api/v1/receptions?${params.toString()}`, isReceptionList, requestOptions);
    },
    getQualityMeasurements: (requestOptions) =>
      request('/api/v1/quality/measurements', isQualityMeasurements, requestOptions),
    getQualitySeries: (query, requestOptions) => {
      const params = new URLSearchParams({
        names: query.names.join(','),
        from: query.from,
        to: query.to,
        maxPoints: String(query.maxPoints),
      });
      return request(`/api/v1/quality/series?${params.toString()}`, isQualitySeriesAnswer, requestOptions);
    },
    getReceptionFacets: (requestOptions) => request('/api/v1/receptions/facets', isReceptionFacets, requestOptions),
    getReceptionSettingChanges: (query, requestOptions) => {
      const params = new URLSearchParams({ from: query.from, to: query.to });
      if (query.reception !== undefined) params.set('reception', query.reception);
      if (query.limit !== undefined) params.set('limit', String(query.limit));
      return request(`/api/v1/receptions/setting-changes?${params.toString()}`, isReceptionSettingChanges, requestOptions);
    },
    getReception: (id, requestOptions) =>
      request(`/api/v1/receptions/${encodeURIComponent(id)}`, isReceptionDetail, requestOptions),
    getReceptionProducts: (id, page, requestOptions) =>
      request(
        `/api/v1/receptions/${encodeURIComponent(id)}/products?limit=${String(page.limit)}&offset=${String(page.offset)}`,
        isProductList,
        requestOptions,
      ),
    getTilesManifest: (id, requestOptions) =>
      request(`/api/v1/products/${encodeURIComponent(id)}/tiles`, isTilesManifest, requestOptions),
    getPlugins: (requestOptions) => request('/api/v1/plugins', isPluginList, requestOptions),
    getPlugin: (id, requestOptions) =>
      request(`/api/v1/plugins/${encodeURIComponent(id)}`, isPluginDetail, requestOptions),
    getSdrDevices: (requestOptions) => request('/api/v1/sdr/devices', isSdrDeviceList, requestOptions),
    rescanSdrDevices: (requestOptions) =>
      request('/api/v1/sdr/devices/rescan', isSdrRescan, { ...requestOptions, method: 'POST' }),
    testRemoteSource: (id, requestOptions) =>
      request(`/api/v1/sdr/remote-sources/${encodeURIComponent(id)}/test`, isSdrRemoteTest, {
        ...requestOptions,
        method: 'POST',
      }),
    getSdrDeviceStatus: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/status`, isSdrDeviceStatus, requestOptions),
    connectSdrDevice: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/connect`, isSdrDeviceDetail, {
        ...requestOptions,
        method: 'POST',
      }).then((detail) => detail.status),
    disconnectSdrDevice: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/disconnect`, isSdrDeviceDetail, {
        ...requestOptions,
        method: 'POST',
      }).then((detail) => detail.status),
    changeSdrSettings: (id, changes, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/settings`, isSdrDeviceDetail, {
        ...requestOptions,
        method: 'PUT',
        body: changes,
      }).then((detail) => detail.status),
    getSpectrum: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/spectrum`, isSpectrumInfo, requestOptions),
    changeSpectrum: (id, changes, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/spectrum`, isSpectrumInfo, {
        ...requestOptions,
        method: 'PUT',
        body: changes,
      }),
    getAlignmentSignal: (device, requestOptions) =>
      request(
        `/api/v1/antenna/alignment/signal${device === null ? '' : `?device=${encodeURIComponent(device)}`}`,
        isAlignmentSignal,
        requestOptions,
      ),
    getAlignmentLog: (requestOptions) => request('/api/v1/antenna/alignment/log', isAlignmentLog, requestOptions),
    recordAlignment: (entry, requestOptions) =>
      request('/api/v1/antenna/alignment/log', isAlignmentEntryBody, { ...requestOptions, method: 'POST', body: entry }),
    getAlignmentAssistant: (requestOptions) =>
      request('/api/v1/antenna/alignment/assistant', isAlignmentAssistant, requestOptions),
    putAlignmentAssistant: (state, requestOptions) =>
      request('/api/v1/antenna/alignment/assistant', isAlignmentAssistant, { ...requestOptions, method: 'PUT', body: state }),
    clearAlignmentAssistant: (requestOptions) =>
      request('/api/v1/antenna/alignment/assistant', isAlignmentAssistantCleared, { ...requestOptions, method: 'DELETE' }),
    deleteAlignmentEntry: (id, requestOptions) =>
      request(`/api/v1/antenna/alignment/log/${String(id)}`, isAlignmentDeleted, { ...requestOptions, method: 'DELETE' }),
    getOrbital: (requestOptions) => request('/api/v1/antenna/orbital', isOrbitalOverview, requestOptions),
    getMagneticModel: (requestOptions) => request('/api/v1/antenna/magnetic-model', isMagneticModelState, requestOptions),
    // The download may take a while on a slow link: the server allows it a minute.
    updateMagneticModel: (requestOptions) =>
      request('/api/v1/antenna/magnetic-model/update', isMagneticModelState, { timeoutMs: 90_000, ...requestOptions, method: 'POST' }),
    // A refresh asks several servers one after the other: it may take longer than the default limit.
    refreshOrbital: (requestOptions) =>
      request('/api/v1/antenna/orbital/refresh', isOrbitalRefreshReport, {
        timeoutMs: 120_000,
        ...requestOptions,
        method: 'POST',
      }),
    uploadOrbital: (upload, requestOptions) =>
      request('/api/v1/antenna/orbital/upload', isOrbitalUploadResult, { ...requestOptions, method: 'POST', body: upload }),
    getOrbitalElements: (noradId, requestOptions) =>
      request(`/api/v1/antenna/orbital/${String(noradId)}`, isOrbitalElements, requestOptions),
    deleteOrbital: (noradId, requestOptions) =>
      request(`/api/v1/antenna/orbital/${String(noradId)}`, isOrbitalDeleted, { ...requestOptions, method: 'DELETE' }),
    getOrbitalPosition: (noradId, at, requestOptions) =>
      request(
        `/api/v1/antenna/orbital/${String(noradId)}/position${at === undefined ? '' : `?at=${encodeURIComponent(at)}`}`,
        isOrbitalPosition,
        requestOptions,
      ),
    getSatelliteOffer: (requestOptions) => request('/api/v1/antenna/satellites', isSatelliteOfferAnswer, requestOptions),
    getAlignmentPhone: (requestOptions) => request('/api/v1/antenna/alignment/phone', isAlignmentPhone, requestOptions),
    getStationCertificate: (requestOptions) => request('/api/v1/system/certificate', isStationCertificate, requestOptions),
    sayPhoneIsAligning: (requestOptions) =>
      request('/api/v1/antenna/alignment/phone', isNoContent, { ...requestOptions, method: 'POST', body: {} }),
    getPointing: (query, requestOptions) => {
      const parts: string[] = [];
      if (query?.satellite !== undefined) parts.push(`satellite=${encodeURIComponent(query.satellite)}`);
      if (query?.at !== undefined) parts.push(`at=${encodeURIComponent(query.at)}`);
      if (query?.source !== undefined) parts.push(`source=${query.source}`);
      return request(
        `/api/v1/antenna/pointing${parts.length === 0 ? '' : `?${parts.join('&')}`}`,
        isPointing,
        requestOptions,
      );
    },
    getPasses: (query, requestOptions) => request(`/api/v1/antenna/passes${passQueryString(query)}`, isPassPrediction, requestOptions),
    getSignalQuality: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/signal-quality`, isSignalQualityInfo, requestOptions),
    setQualityBand: (id, band, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/signal-quality`, isSignalQualityInfo, {
        ...requestOptions,
        method: 'PUT',
        body: band,
      }),
    clearQualityBand: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/signal-quality`, isSignalQualityInfo, {
        ...requestOptions,
        method: 'DELETE',
      }),
    getSdrCapabilities: (id, requestOptions) =>
      request(
        `/api/v1/sdr/devices/${encodeURIComponent(id)}/capabilities`,
        isSdrCapabilitiesAnswer,
        requestOptions,
      ),
    probeSdrDevice: (id, requestOptions) =>
      request(`/api/v1/sdr/devices/${encodeURIComponent(id)}/probe`, isSdrCapabilitiesAnswer, {
        ...requestOptions,
        method: 'POST',
      }),
    getPipelines: (requestOptions) => request('/api/v1/pipelines', isPipelineList, requestOptions),
    getPipeline: (name, requestOptions) =>
      request(`/api/v1/pipelines/${encodeURIComponent(name)}`, isPipelineDetail, requestOptions),
    commandPipeline: (name, command, requestOptions) =>
      request(`/api/v1/pipelines/${encodeURIComponent(name)}/${command}`, isPipelineDetail, {
        ...requestOptions,
        method: 'POST',
      }),
    changePipelineParameters: (name, changes, requestOptions) =>
      request(`/api/v1/pipelines/${encodeURIComponent(name)}/parameters`, isPipelineDetail, {
        ...requestOptions,
        method: 'PUT',
        body: { changes },
      }),
    getMonitorSnapshot: (requestOptions) =>
      request('/api/v1/monitor/snapshot', isMonitorSnapshot, requestOptions),
    getMetricsSeries: (requestOptions) => request(METRICS_SERIES_PATH, isSeriesList, requestOptions),
    getMetricsHistory: (query, requestOptions) =>
      request(`${METRICS_HISTORY_PATH}${historyQueryString(query)}`, isHistoryAnswer, requestOptions),
    getLogs: (query, requestOptions) =>
      request(`/api/v1/logs${logsQueryString(query)}`, isLogsPage, requestOptions),
    getAlerts: (query, requestOptions) =>
      request(`${ALERTS_PATH}${alertsQueryString(query)}`, isAlertsPage, requestOptions),
    getAlertRules: (requestOptions) => request(`${ALERTS_PATH}/rules`, isAlertRules, requestOptions),
    getAlertChannels: (requestOptions) => request(`${ALERTS_PATH}/channels`, isAlertChannels, requestOptions),
    testAlertChannel: (channel, requestOptions) =>
      request(`${ALERTS_PATH}/channels/${encodeURIComponent(channel)}/test`, isAlertDeliveryOutcome, {
        timeoutMs: 30_000,
        ...requestOptions,
        method: 'POST',
        body: {},
      }),
    setAlertChannelSecret: (channel, secret, requestOptions) =>
      request(`${ALERTS_PATH}/channels/${encodeURIComponent(channel)}/secret`, isAlertChannelSecret, {
        ...requestOptions,
        method: 'PUT',
        body: { secret },
      }),
    removeAlertChannelSecret: (channel, requestOptions) =>
      request(`${ALERTS_PATH}/channels/${encodeURIComponent(channel)}/secret`, isAlertChannelSecret, {
        ...requestOptions,
        method: 'DELETE',
      }),
    acknowledgeAlert: (id, requestOptions) =>
      request(`${ALERTS_PATH}/${encodeURIComponent(id)}/acknowledge`, isAlertAcknowledged, {
        ...requestOptions,
        method: 'POST',
        body: {},
      }),
    reportFrontendError: (report, requestOptions) =>
      request('/api/v1/logs/frontend', isNoContent, { ...requestOptions, method: 'POST', body: report }),
    getMonitorHistory: (name, requestOptions) =>
      request(
        `/api/v1/monitor/history/${encodeURIComponent(name)}`,
        isMonitorHistory,
        requestOptions,
      ),
  };
}

/** The error for a request that did not complete: timeout, cancellation or network failure. */
function interrupted(cause: unknown, timedOut: boolean, signal?: AbortSignal): ApiClientError {
  if (timedOut) {
    return new ApiClientError({
      kind: 'timeout',
      code: CLIENT_ERROR_CODES.timeout,
      message: 'The server did not answer in time.',
      status: null,
      cause,
    });
  }
  if (signal?.aborted === true) {
    return new ApiClientError({
      kind: 'aborted',
      code: CLIENT_ERROR_CODES.aborted,
      message: 'The request was cancelled.',
      status: null,
      cause,
    });
  }
  return new ApiClientError({
    kind: 'network',
    code: CLIENT_ERROR_CODES.network,
    message: 'The server could not be reached.',
    status: null,
    cause,
  });
}

function parse(text: string): { ok: true; value: unknown } | { ok: false } {
  try {
    return { ok: true, value: JSON.parse(text) as unknown };
  } catch {
    return { ok: false };
  }
}

/** The `Retry-After` of an answer in seconds (the server sends whole seconds), or `null`. */
function retryAfter(response: Response): number | null {
  const value = response.headers.get('Retry-After');
  if (value === null || !/^\d+$/.test(value.trim())) return null;
  return Number(value.trim());
}

function interpret<T>(
  response: Response,
  text: string,
  accept: (body: unknown) => body is T,
): T {
  // A `204 No Content` (a `DELETE`) has no body: it reads as `null`.
  const parsed = response.status === 204 && text === '' ? ({ ok: true, value: null } as const) : parse(text);
  if (!response.ok) {
    if (parsed.ok && isApiErrorBody(parsed.value)) {
      const { error } = parsed.value;
      throw new ApiClientError({
        kind: 'api',
        code: error.code,
        message: error.message,
        status: response.status,
        errorClass: error.class,
        requestId: error.requestId,
        fields: error.fields ?? [],
        retryAfterSeconds: retryAfter(response),
        body: parsed.value,
      });
    }
    // An error status with no error body: not from the backend (a proxy, a stopped backend behind
    // the development server).
    throw new ApiClientError({
      kind: 'malformed',
      code: CLIENT_ERROR_CODES.unexpected,
      message: 'The server answered with an unexpected error.',
      status: response.status,
    });
  }
  if (parsed.ok && accept(parsed.value)) {
    return parsed.value;
  }
  throw new ApiClientError({
    kind: 'malformed',
    code: CLIENT_ERROR_CODES.malformed,
    message: 'The server answered with data the interface does not understand.',
    status: response.status,
  });
}
