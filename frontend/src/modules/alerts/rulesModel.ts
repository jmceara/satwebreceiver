// SPDX-License-Identifier: GPL-3.0-or-later

import { ALERT_SOURCES, type AlertCondition, type AlertNoise, type AlertQuietPeriod, type AlertRule, type AlertSeverity } from '../../api/alerts';

/** What a source accepts in a rule; mirrors `AlertSource::spec()` of `swr-config`, which still validates every save. */
export interface SourceSpec {
  readonly conditions: readonly AlertCondition[];
  /** Unit of the threshold; `null` for a source without one. */
  readonly unit: string | null;
  readonly minimum: number;
  readonly maximum: number;
}

const STATE: SourceSpec = { conditions: ['active'], unit: null, minimum: 0, maximum: 0 };
const EVENT: SourceSpec = { conditions: ['occurs'], unit: null, minimum: 0, maximum: 0 };
const above = (unit: string, minimum: number, maximum: number): SourceSpec => ({ conditions: ['above'], unit, minimum, maximum });

const SPECS: Readonly<Record<string, SourceSpec>> = {
  'device.disconnected': STATE,
  'module.warning': STATE,
  'module.error': STATE,
  'pipeline.warning': STATE,
  'pipeline.error': STATE,
  'pipeline.lock_lost': STATE,
  'storage.low_space': STATE,
  'storage.critical_space': STATE,
  'storage.retention_executed': EVENT,
  'security.lockout': EVENT,
  'configuration.changed': EVENT,
  'backup.failed': EVENT,
  'alert.delivery_failed': EVENT,
  'reception.sample_loss': above('samples/min', 0, 1e12),
  'reception.buffer_overruns': above('blocks/min', 0, 1e9),
  'signal.mer': { conditions: ['below'], unit: 'dB', minimum: -20, maximum: 60 },
  'products.received': { conditions: ['absent'], unit: 'min', minimum: 1, maximum: 43_200 },
  'system.temperature': above('celsius', -40, 150),
  'signal.channel_error_rate': above('percent', 0, 100),
  'storage.used': above('percent', 0, 100),
  'system.cpu': above('percent', 0, 100),
  'system.memory': above('percent', 0, 100),
  'security.sign_in_failed': above('attempts/min', 0, 10_000),
};

/** The sources this version reads (`AlertSource::is_connected`); a rule on another one is kept and never fires. */
const CONNECTED: readonly string[] = [
  'device.disconnected',
  'module.warning',
  'module.error',
  'pipeline.warning',
  'pipeline.error',
  'pipeline.lock_lost',
  'products.received',
  'storage.low_space',
  'storage.critical_space',
  'storage.retention_executed',
  'configuration.changed',
  'reception.sample_loss',
  'reception.buffer_overruns',
  'signal.mer',
  'signal.channel_error_rate',
  'storage.used',
  'system.temperature',
  'system.cpu',
  'system.memory',
  'security.sign_in_failed',
  'security.lockout',
  'backup.failed',
  'alert.delivery_failed',
];

/** The spec of a source; a name the interface does not know accepts what the server says. */
export function specOf(source: string): SourceSpec | null {
  return SPECS[source] ?? null;
}

export const isImplemented = (source: string): boolean => CONNECTED.includes(source);

/** Whether a condition has a threshold / a duration (`AlertCondition::has_threshold`, `has_duration`). */
export const hasThreshold = (condition: AlertCondition): boolean => condition === 'above' || condition === 'below' || condition === 'absent';
export const hasDuration = (condition: AlertCondition): boolean => condition === 'active' || condition === 'above' || condition === 'below';

/** A rule being edited: numbers are text until they are saved. */
export interface RuleDraft {
  readonly id: string;
  readonly source: string;
  readonly condition: AlertCondition;
  readonly threshold: string;
  readonly forSeconds: string;
  readonly severity: AlertSeverity;
  readonly enabled: boolean;
}

/** The first source a new rule can take: an implemented one. */
export function newDraft(): RuleDraft {
  const source = ALERT_SOURCES.find(isImplemented) ?? ALERT_SOURCES[0];
  const spec = specOf(source);
  return { id: '', source, condition: spec?.conditions[0] ?? 'active', threshold: '', forSeconds: '0', severity: 'warning', enabled: true };
}

export function draftOf(rule: AlertRule): RuleDraft {
  return {
    id: rule.id,
    source: rule.source,
    condition: rule.condition,
    threshold: rule.threshold === undefined ? '' : String(rule.threshold),
    forSeconds: String(rule.forSeconds),
    severity: rule.severity,
    enabled: rule.enabled,
  };
}

/** The draft with another source: the condition falls back to one the source accepts, and the threshold clears when it has none. */
export function withSource(draft: RuleDraft, source: string): RuleDraft {
  const conditions = specOf(source)?.conditions ?? [];
  const condition = conditions.includes(draft.condition) ? draft.condition : (conditions[0] ?? draft.condition);
  return { ...draft, source, condition, threshold: hasThreshold(condition) ? draft.threshold : '' };
}

/** A number typed in a field; `null` when it is empty or not a number (the server then says what is wrong). */
export function numberOf(text: string): number | null {
  const trimmed = text.trim();
  if (trimmed === '') return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

/** The JSON object of a rule in `alerts.rules` (without its identifier). */
export function ruleBody(draft: RuleDraft): Record<string, unknown> {
  const body: Record<string, unknown> = {
    source: draft.source,
    condition: draft.condition,
    forSeconds: hasDuration(draft.condition) ? (numberOf(draft.forSeconds) ?? draft.forSeconds) : 0,
    severity: draft.severity,
    enabled: draft.enabled,
  };
  if (hasThreshold(draft.condition)) body['threshold'] = numberOf(draft.threshold) ?? draft.threshold;
  return body;
}

/** `alerts.rules` as stored, one entry for each rule. */
export function rulesBody(rules: readonly AlertRule[]): Record<string, Record<string, unknown>> {
  return Object.fromEntries(rules.map((rule) => [rule.id, ruleBody(draftOf(rule))]));
}

/** The JSON object of `alerts.noise`. */
export function noiseBody(noise: AlertNoise): Record<string, unknown> {
  return {
    repeatIntervalMinutes: noise.repeatIntervalMinutes,
    groupingSeconds: noise.groupingSeconds,
    quietPeriods: noise.quietPeriods.map((period) => ({ from: period.from, to: period.to, days: [...period.days] })),
    quietMinimumSeverity: noise.quietMinimumSeverity,
  };
}

/** Noise settings being edited. */
export interface NoiseDraft {
  readonly repeatIntervalMinutes: string;
  readonly groupingSeconds: string;
  readonly quietPeriods: readonly AlertQuietPeriod[];
  readonly quietMinimumSeverity: AlertSeverity;
}

export function noiseDraftOf(noise: AlertNoise): NoiseDraft {
  return {
    repeatIntervalMinutes: String(noise.repeatIntervalMinutes),
    groupingSeconds: String(noise.groupingSeconds),
    quietPeriods: noise.quietPeriods,
    quietMinimumSeverity: noise.quietMinimumSeverity,
  };
}

export function noiseOfDraft(draft: NoiseDraft): Record<string, unknown> {
  return {
    repeatIntervalMinutes: numberOf(draft.repeatIntervalMinutes) ?? draft.repeatIntervalMinutes,
    groupingSeconds: numberOf(draft.groupingSeconds) ?? draft.groupingSeconds,
    quietPeriods: draft.quietPeriods.map((period) => ({ from: period.from, to: period.to, days: [...period.days] })),
    quietMinimumSeverity: draft.quietMinimumSeverity,
  };
}

/** Names of the days of a quiet period, Monday first. */
export const ALERT_DAYS = ['mon', 'tue', 'wed', 'thu', 'fri', 'sat', 'sun'] as const;
/** Most quiet periods. */
export const MAX_QUIET_PERIODS = 8;
