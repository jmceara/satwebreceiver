// SPDX-License-Identifier: GPL-3.0-or-later

import { Table2 } from 'lucide-react';
import { useMemo } from 'react';

import type { Measurement } from '../../../api/types';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit, thresholdState } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { usePageData } from '../data/PageData';
import { liveValueOf } from './NumberCardWidget';

/**
 * The groups of `metric-table` that are read from the live snapshot of the monitor (task 409). A group is a list of
 * measurement names, or a prefix; a measurement the station does not provide is left out, never shown as zero.
 */
export const SNAPSHOT_GROUPS = {
  resources: { names: ['cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent', 'memory.used_bytes', 'memory.total_bytes', 'temperature.cpu_celsius'], prefix: null },
  losses: {
    names: ['pipeline.packets_received', 'pipeline.packets_lost', 'pipeline.decoding_errors', 'pipeline.data_errors', 'pipeline.sync_losses', 'reception.sample_loss', 'reception.buffer_overruns', 'reception.buffer_underruns'],
    prefix: null,
  },
  disk: { names: ['database.size'], prefix: 'storage.' },
} as const;

export type SnapshotGroup = keyof typeof SNAPSHOT_GROUPS;

export function isSnapshotGroup(value: unknown): value is SnapshotGroup {
  return typeof value === 'string' && value in SNAPSHOT_GROUPS;
}

/** The names of a group that the snapshot has, in the order of the group. */
export function groupNames(group: SnapshotGroup, present: readonly string[]): readonly string[] {
  const { names, prefix } = SNAPSHOT_GROUPS[group];
  const known = (names as readonly string[]).filter((name) => present.includes(name));
  const extra = prefix === null ? [] : present.filter((name) => name.startsWith(prefix) && !known.includes(name)).sort();
  return [...known, ...extra];
}

export function SnapshotGroupTable({ group }: { readonly group: SnapshotGroup }) {
  const { t, formatNumber } = useI18n();
  const labelOf = useSeriesLabel();
  const { monitor } = usePageData();
  const measurements = monitor.status === 'ready' ? monitor.snapshot.measurements : null;
  const rows = useMemo(() => {
    if (measurements === null) return [];
    const byName = new Map<string, Measurement>(measurements.map((entry) => [entry.name, entry]));
    return groupNames(group, [...byName.keys()]).flatMap((name) => {
      const entry = byName.get(name);
      return entry === undefined ? [] : [entry];
    });
  }, [group, measurements]);
  if (monitor.status === 'loading') return <LoadingIndicator />;
  if (monitor.status === 'error') return <ErrorBlock error={monitor.error} onRetry={monitor.reload} />;
  if (rows.length === 0) return <EmptyState icon={Table2} title={t('groupTable.emptyTitle')}>
        {t('groupTable.emptyText')}
      </EmptyState>;
  return (
    <table className="all-metrics-table group-table">
      <caption className="visually-hidden">{t('groupTable.caption')}</caption>
      <thead>
        <tr>
          <th scope="col">{t('allMetrics.name')}</th>
          <th scope="col">{t('allMetrics.value')}</th>
        </tr>
      </thead>
      <tbody>
        {rows.map((entry) => {
          const value = liveValueOf(entry);
          const state = thresholdState(value, entry.thresholds ?? null);
          return (
            <tr key={entry.name} data-state={state ?? 'none'}>
              <th scope="row">{labelOf(entry.name)}</th>
              <td data-label={t('allMetrics.value')}>
                {formatWithUnit(value, entry.unit, formatNumber)}
                {state !== null && state !== 'ok' && <span className="group-table-state"> {t(state === 'warning' ? 'cards.state.warning' : 'cards.state.error')}</span>}
              </td>
            </tr>
          );
        })}
      </tbody>
    </table>
  );
}
