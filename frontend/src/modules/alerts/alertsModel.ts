// SPDX-License-Identifier: GPL-3.0-or-later

import { ALERT_SOURCES, type AlertRecord, type AlertSeverity, type AlertState, type AlertsQuery } from '../../api/alerts';
import type { Tone } from '../../components/Badge';
import type { TranslationKey } from '../../i18n/catalog';

/** Alerts on a page of the list. */
export const PAGE_SIZE = 50;

/** The filters of the list. Empty text selects everything. */
export interface AlertView {
  readonly severity: AlertSeverity | '';
  readonly source: string;
  readonly state: AlertState | '';
  /** `''` all, `'no'` waiting for acknowledgment, `'yes'` acknowledged. */
  readonly acknowledged: '' | 'yes' | 'no';
  /** Local date-time (`YYYY-MM-DDTHH:mm`, read as UTC) or empty. */
  readonly from: string;
  readonly to: string;
}

export const EMPTY_VIEW: AlertView = { severity: '', source: '', state: '', acknowledged: '', from: '', to: '' };

/** How many filters are set. */
export function activeFilterCount(view: AlertView): number {
  return Object.values(view).filter((value) => value !== '').length;
}

/** The query of a view and a page; `from` and `to` are already UTC (or `undefined`). */
export function queryOf(view: AlertView, page: number, from: string | undefined, to: string | undefined): AlertsQuery {
  return {
    severity: view.severity === '' ? undefined : view.severity,
    source: view.source === '' ? undefined : view.source,
    state: view.state === '' ? undefined : view.state,
    acknowledged: view.acknowledged === '' ? undefined : view.acknowledged === 'yes',
    from,
    to,
    offset: (page - 1) * PAGE_SIZE,
    limit: PAGE_SIZE,
  };
}

/** The color of a severity; the text always says it too. */
export function severityTone(severity: AlertSeverity): Tone {
  return severity === 'critical' ? 'error' : severity === 'warning' ? 'attention' : 'info';
}

/** The color of a state: an ended alert is shown quiet, not as an alarm. */
export function stateTone(state: AlertState): Tone | undefined {
  return state === 'active' ? 'attention' : state === 'resolved' ? 'success' : undefined;
}

/** Catalog key of a source name (`device.disconnected` → `alerts.source.device_disconnected`), or `null` when unknown. */
export function sourceKey(source: string): TranslationKey | null {
  return (ALERT_SOURCES as readonly string[]).includes(source)
    ? (`alerts.source.${source.replace('.', '_')}` as TranslationKey)
    : null;
}

/** Whether the alert still waits for an acknowledgment. */
export const isPending = (alert: AlertRecord): boolean => alert.acknowledged === null;
