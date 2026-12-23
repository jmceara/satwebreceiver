// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from './client';
import type { SocketClient } from './socket';

/** Name of the channel with one notice for each record the alert evaluation makes (task 315). */
export const ALERTS_CHANNEL = 'alerts.events';
/** Path of the alert history. */
export const ALERTS_PATH = '/api/v1/alerts';

/** Event of the window an acknowledgment fires, so the indicator reads the count again. */
export const ALERTS_CHANGED_EVENT = 'swr:alerts-changed';

/** The severities, least first. */
export const ALERT_SEVERITIES = ['information', 'warning', 'critical'] as const;
export type AlertSeverity = (typeof ALERT_SEVERITIES)[number];

/** The states of an alert: still followed, cleared, or no longer followed without knowing if it cleared. */
export const ALERT_STATES = ['active', 'resolved', 'withdrawn'] as const;
export type AlertState = (typeof ALERT_STATES)[number];

/** The sources the server knows (`AlertSource` names); a name outside the list is shown as it is. */
export const ALERT_SOURCES = [
  'device.disconnected',
  'module.warning',
  'module.error',
  'pipeline.warning',
  'pipeline.error',
  'pipeline.lock_lost',
  'reception.sample_loss',
  'reception.buffer_overruns',
  'signal.mer',
  'signal.channel_error_rate',
  'products.received',
  'storage.low_space',
  'storage.critical_space',
  'storage.used',
  'storage.retention_executed',
  'system.temperature',
  'system.cpu',
  'system.memory',
  'security.sign_in_failed',
  'security.lockout',
  'configuration.changed',
  'backup.failed',
  'alert.delivery_failed',
] as const;

/** Who acknowledged an alert, and when (UTC, RFC 3339). */
export interface AlertAcknowledgment {
  readonly at: string;
  readonly by: string;
}

/** One alert of `GET /api/v1/alerts`. */
export interface AlertRecord {
  readonly id: string;
  readonly rule: string;
  readonly source: string;
  readonly condition: string;
  readonly threshold: number | null;
  readonly severity: AlertSeverity;
  readonly subjects: readonly string[];
  readonly subjectCount: number;
  readonly value: number | null;
  readonly occurrences: number;
  readonly state: AlertState;
  readonly since: string;
  readonly raised: string;
  readonly repeated: string | null;
  readonly repeats: number;
  readonly ended: string | null;
  readonly acknowledged: AlertAcknowledgment | null;
}

/** A page of the history, last raised first. */
export interface AlertsPage {
  readonly items: readonly AlertRecord[];
  readonly total: number;
  readonly offset: number;
  readonly limit: number;
}

/** What the history is filtered by; absent members select everything. Times are UTC with `Z`. */
export interface AlertsQuery {
  readonly severity?: AlertSeverity | undefined;
  readonly source?: string | undefined;
  readonly state?: AlertState | undefined;
  readonly acknowledged?: boolean | undefined;
  readonly from?: string | undefined;
  readonly to?: string | undefined;
  readonly offset?: number | undefined;
  readonly limit?: number | undefined;
}

/** A message of `alerts.events`; the notice carries no acknowledgment, the history does. */
export interface AlertNotice {
  readonly event: 'raised' | 'repeated' | 'resolved' | 'withdrawn';
  readonly alert: { readonly id: string; readonly rule: string; readonly source: string; readonly severity: AlertSeverity };
}

/** The answer of an acknowledgment. */
export interface AlertAcknowledged {
  readonly alert: AlertRecord;
  readonly changed: boolean;
}

/** The conditions of a rule, as `AlertCondition` names them. */
export const ALERT_CONDITIONS = ['active', 'occurs', 'above', 'below', 'absent'] as const;
export type AlertCondition = (typeof ALERT_CONDITIONS)[number];

/** One rule of `GET /api/v1/alerts/rules`; `status` says whether this version reads its source. */
export interface AlertRule {
  readonly id: string;
  readonly source: string;
  readonly condition: AlertCondition;
  readonly threshold?: number | undefined;
  readonly forSeconds: number;
  readonly severity: AlertSeverity;
  readonly enabled: boolean;
  readonly status: 'available' | 'notImplemented';
}

/** A daily window in which alerts are held back. */
export interface AlertQuietPeriod {
  readonly from: string;
  readonly to: string;
  readonly days: readonly string[];
}

/** `alerts.noise`. */
export interface AlertNoise {
  readonly repeatIntervalMinutes: number;
  readonly groupingSeconds: number;
  readonly quietPeriods: readonly AlertQuietPeriod[];
  readonly quietMinimumSeverity: AlertSeverity;
}

/** Body of `GET /api/v1/alerts/rules`; `revision` is the sequence of the configuration it was read from. */
export interface AlertRules {
  readonly items: readonly AlertRule[];
  readonly noise: AlertNoise;
  readonly revision: number;
}

/** Event of the window a save of the channels fires, so the rule editor reads its revision again. */
export const ALERT_SETTINGS_CHANGED_EVENT = 'swr:alert-settings-changed';

/** What the rule editor needs from the application. */
export interface AlertRuleServices {
  readonly api: Pick<ApiClient, 'getAlertRules' | 'getConfig' | 'saveConfigSection'>;
}

/** The end of a delivery; `error` is a stable code, `null` when it was delivered. */
export interface AlertDeliveryOutcome {
  readonly at: string;
  readonly delivered: boolean;
  readonly error: string | null;
  /** HTTP status, when the server refused the message. */
  readonly status: number | null;
  readonly attempts: number;
  readonly test: boolean;
}

/** What a delivery channel did since the start; `secretSet` is `null` when it cannot be known now. */
export interface AlertChannelStatus {
  readonly channel: string;
  readonly enabled: boolean;
  readonly configured: boolean;
  readonly secretSet: boolean | null;
  readonly queued: number;
  readonly delivered: number;
  readonly failed: number;
  readonly dropped: number;
  readonly last: AlertDeliveryOutcome | null;
}

/** Body of `GET /api/v1/alerts/channels`. */
export interface AlertChannels {
  readonly items: readonly AlertChannelStatus[];
}

/** Answer to a change of a secret; the secret itself never comes back. */
export interface AlertChannelSecret {
  readonly channel: string;
  readonly secretSet: boolean;
}

/** `alerts.channels.webhook` of the configuration. */
export interface WebhookSettings {
  readonly enabled: boolean;
  readonly url?: string;
  readonly allowPrivate: boolean;
  readonly minimumSeverity: AlertSeverity;
  readonly headerName: string;
}

/** `alerts.channels.telegram` of the configuration (task 320). */
export interface TelegramSettings {
  readonly enabled: boolean;
  readonly chatId?: string;
  readonly minimumSeverity: AlertSeverity;
}

/** What the channel settings need from the application. */
export interface AlertChannelServices {
  readonly api: Pick<
    ApiClient,
    'getAlertChannels' | 'getConfig' | 'saveConfigSection' | 'setAlertChannelSecret' | 'removeAlertChannelSecret' | 'testAlertChannel'
  >;
}

/** What the alert screens need from the application. */
export interface AlertServices {
  readonly api: Pick<ApiClient, 'getAlerts' | 'acknowledgeAlert'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** The query string (with its `?`, or empty) of a history request. */
export function alertsQueryString(query: AlertsQuery): string {
  const params = new URLSearchParams();
  if (query.severity !== undefined) params.set('severity', query.severity);
  if (query.source !== undefined && query.source !== '') params.set('source', query.source);
  if (query.state !== undefined) params.set('state', query.state);
  if (query.acknowledged !== undefined) params.set('acknowledged', String(query.acknowledged));
  if (query.from !== undefined) params.set('from', query.from);
  if (query.to !== undefined) params.set('to', query.to);
  if (query.offset !== undefined && query.offset > 0) params.set('offset', String(query.offset));
  if (query.limit !== undefined) params.set('limit', String(query.limit));
  const encoded = params.toString();
  return encoded === '' ? '' : `?${encoded}`;
}

/** The most severe of `severities`, or `null` for none. */
export function highestSeverity(severities: readonly AlertSeverity[]): AlertSeverity | null {
  let best: AlertSeverity | null = null;
  for (const severity of severities) {
    if (best === null || ALERT_SEVERITIES.indexOf(severity) > ALERT_SEVERITIES.indexOf(best)) best = severity;
  }
  return best;
}

// ---- guards ------------------------------------------------------------------------------------

type Json = Record<string, unknown>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}
const isText = (value: unknown): value is string => typeof value === 'string';
const isTextOrNull = (value: unknown): value is string | null => value === null || typeof value === 'string';
const isNumberOrNull = (value: unknown): value is number | null => value === null || (typeof value === 'number' && Number.isFinite(value));
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && value >= 0;
const isSeverity = (value: unknown): value is AlertSeverity => ALERT_SEVERITIES.some((s) => s === value);
const isState = (value: unknown): value is AlertState => ALERT_STATES.some((s) => s === value);

function isAcknowledgment(value: unknown): value is AlertAcknowledgment {
  return value === null || (isObject(value) && isText(value['at']) && isText(value['by']));
}

export function isAlertRecord(value: unknown): value is AlertRecord {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['rule']) &&
    isText(value['source']) &&
    isText(value['condition']) &&
    isNumberOrNull(value['threshold']) &&
    isSeverity(value['severity']) &&
    Array.isArray(value['subjects']) &&
    value['subjects'].every(isText) &&
    isCount(value['subjectCount']) &&
    isNumberOrNull(value['value']) &&
    isCount(value['occurrences']) &&
    isState(value['state']) &&
    isText(value['since']) &&
    isText(value['raised']) &&
    isTextOrNull(value['repeated']) &&
    isCount(value['repeats']) &&
    isTextOrNull(value['ended']) &&
    isAcknowledgment(value['acknowledged'])
  );
}

/** `GET /api/v1/alerts`. */
export function isAlertsPage(value: unknown): value is AlertsPage {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isAlertRecord) &&
    isCount(value['total']) &&
    isCount(value['offset']) &&
    isCount(value['limit'])
  );
}

/** `POST /api/v1/alerts/{id}/acknowledge`. */
export function isAlertAcknowledged(value: unknown): value is AlertAcknowledged {
  return isObject(value) && isAlertRecord(value['alert']) && typeof value['changed'] === 'boolean';
}

const isCondition = (value: unknown): value is AlertCondition => ALERT_CONDITIONS.some((c) => c === value);

function isAlertRule(value: unknown): value is AlertRule {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['source']) &&
    isCondition(value['condition']) &&
    (value['threshold'] === undefined || isNumberOrNull(value['threshold'])) &&
    isCount(value['forSeconds']) &&
    isSeverity(value['severity']) &&
    typeof value['enabled'] === 'boolean' &&
    (value['status'] === 'available' || value['status'] === 'notImplemented')
  );
}

function isAlertNoise(value: unknown): value is AlertNoise {
  return (
    isObject(value) &&
    isCount(value['repeatIntervalMinutes']) &&
    isCount(value['groupingSeconds']) &&
    isSeverity(value['quietMinimumSeverity']) &&
    Array.isArray(value['quietPeriods']) &&
    value['quietPeriods'].every(
      (period: unknown) =>
        isObject(period) && isText(period['from']) && isText(period['to']) && Array.isArray(period['days']) && period['days'].every(isText),
    )
  );
}

/** `GET /api/v1/alerts/rules`. */
export function isAlertRules(value: unknown): value is AlertRules {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(isAlertRule) &&
    isAlertNoise(value['noise']) &&
    isCount(value['revision'])
  );
}

export function isAlertDeliveryOutcome(value: unknown): value is AlertDeliveryOutcome {
  return (
    isObject(value) &&
    isText(value['at']) &&
    typeof value['delivered'] === 'boolean' &&
    isTextOrNull(value['error']) &&
    isNumberOrNull(value['status']) &&
    isCount(value['attempts']) &&
    typeof value['test'] === 'boolean'
  );
}

/** `GET /api/v1/alerts/channels`. */
export function isAlertChannels(value: unknown): value is AlertChannels {
  return (
    isObject(value) &&
    Array.isArray(value['items']) &&
    value['items'].every(
      (item: unknown) =>
        isObject(item) &&
        isText(item['channel']) &&
        typeof item['enabled'] === 'boolean' &&
        typeof item['configured'] === 'boolean' &&
        (item['secretSet'] === null || typeof item['secretSet'] === 'boolean') &&
        isCount(item['queued']) &&
        isCount(item['delivered']) &&
        isCount(item['failed']) &&
        isCount(item['dropped']) &&
        (item['last'] === null || isAlertDeliveryOutcome(item['last'])),
    )
  );
}

/** `PUT` and `DELETE /api/v1/alerts/channels/{channel}/secret`. */
export function isAlertChannelSecret(value: unknown): value is AlertChannelSecret {
  return isObject(value) && isText(value['channel']) && typeof value['secretSet'] === 'boolean';
}

/** The webhook settings inside the `alerts` section of the configuration; `null` when it is not as expected. */
export function webhookSettingsOf(section: unknown): WebhookSettings | null {
  const channels = isObject(section) ? section['channels'] : undefined;
  const webhook = isObject(channels) ? channels['webhook'] : undefined;
  if (!isObject(webhook)) return null;
  const { enabled, url, allowPrivate, minimumSeverity, headerName } = webhook;
  if (typeof enabled !== 'boolean' || typeof allowPrivate !== 'boolean' || !isSeverity(minimumSeverity) || !isText(headerName)) return null;
  return { enabled, allowPrivate, minimumSeverity, headerName, ...(isText(url) ? { url } : {}) };
}

/** The Telegram settings inside the `alerts` section of the configuration; `null` when it is not as expected. */
export function telegramSettingsOf(section: unknown): TelegramSettings | null {
  const channels = isObject(section) ? section['channels'] : undefined;
  const telegram = isObject(channels) ? channels['telegram'] : undefined;
  if (!isObject(telegram)) return null;
  const { enabled, chatId, minimumSeverity } = telegram;
  if (typeof enabled !== 'boolean' || !isSeverity(minimumSeverity)) return null;
  return { enabled, minimumSeverity, ...(isText(chatId) ? { chatId } : {}) };
}

/** `alerts.channels.ntfy` of the configuration (task 321). */
export interface NtfySettings {
  readonly enabled: boolean;
  readonly url?: string;
  readonly topic?: string;
  readonly allowPrivate: boolean;
  readonly minimumSeverity: AlertSeverity;
}

/** The ntfy settings inside the `alerts` section of the configuration; `null` when it is not as expected. */
export function ntfySettingsOf(section: unknown): NtfySettings | null {
  const channels = isObject(section) ? section['channels'] : undefined;
  const ntfy = isObject(channels) ? channels['ntfy'] : undefined;
  if (!isObject(ntfy)) return null;
  const { enabled, url, topic, allowPrivate, minimumSeverity } = ntfy;
  if (typeof enabled !== 'boolean' || typeof allowPrivate !== 'boolean' || !isSeverity(minimumSeverity)) return null;
  return { enabled, allowPrivate, minimumSeverity, ...(isText(url) ? { url } : {}), ...(isText(topic) ? { topic } : {}) };
}

/** How the connection to the SMTP server is protected. */
export const SMTP_SECURITIES = ['tls', 'starttls', 'none'] as const;
export type SmtpSecurity = (typeof SMTP_SECURITIES)[number];

/** `alerts.channels.email` of the configuration (task 319). */
export interface EmailSettings {
  readonly enabled: boolean;
  readonly host?: string;
  readonly port: number;
  readonly security: SmtpSecurity;
  readonly username?: string;
  readonly from?: string;
  readonly to: readonly string[];
  readonly allowPrivate: boolean;
  readonly minimumSeverity: AlertSeverity;
}

/** The e-mail settings inside the `alerts` section of the configuration; `null` when it is not as expected. */
export function emailSettingsOf(section: unknown): EmailSettings | null {
  const channels = isObject(section) ? section['channels'] : undefined;
  const email = isObject(channels) ? channels['email'] : undefined;
  if (!isObject(email)) return null;
  const { enabled, host, port, username, from, to, allowPrivate, minimumSeverity } = email;
  const security = SMTP_SECURITIES.find((value) => value === email['security']);
  if (typeof enabled !== 'boolean' || typeof allowPrivate !== 'boolean' || !isSeverity(minimumSeverity)) return null;
  if (typeof port !== 'number' || security === undefined || !Array.isArray(to) || !to.every(isText)) return null;
  return {
    enabled,
    port,
    security,
    to,
    allowPrivate,
    minimumSeverity,
    ...(isText(host) ? { host } : {}),
    ...(isText(username) ? { username } : {}),
    ...(isText(from) ? { from } : {}),
  };
}

/** A message of `alerts.events`. */
export function isAlertNotice(value: unknown): value is AlertNotice {
  return (
    isObject(value) &&
    (value['event'] === 'raised' || value['event'] === 'repeated' || value['event'] === 'resolved' || value['event'] === 'withdrawn') &&
    isObject(value['alert']) &&
    isText(value['alert']['id']) &&
    isText(value['alert']['rule']) &&
    isText(value['alert']['source']) &&
    isSeverity(value['alert']['severity'])
  );
}
