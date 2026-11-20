// SPDX-License-Identifier: GPL-3.0-or-later

import type { Measurement } from '../../api/types';
import type { ChartData } from '../../components/TimeSeriesChart';
import type { HistorySeries } from './useMonitorHistory';

/** A line of a chart: a monitor measurement and the text of its legend. */
export interface LineDef {
  readonly name: string;
  readonly label: string;
}

/** Tokens of `styles/tokens.css`, taken in turn by the lines of a chart. */
export const LINE_COLORS: readonly string[] = ['--acc-info', '--acc-success', '--acc-attention', '--acc-identity', '--acc-error'];

const CORE_PATTERN = /^cpu\.core(\d+)_percent$/;
const VOLUME_PATTERN = /^storage\.volume(\d+)_used_percent$/;

/** The per-core CPU measurements the monitor publishes, in core order. */
export function coreNames(measurements: readonly Measurement[]): readonly string[] {
  return measurements
    .map((m) => ({ name: m.name, index: Number(CORE_PATTERN.exec(m.name)?.[1] ?? Number.NaN) }))
    .filter((entry) => !Number.isNaN(entry.index))
    .sort((a, b) => a.index - b.index)
    .map((entry) => entry.name);
}

/** The volumes the monitor publishes: the used-percent measurement and the mount point, when it is text. */
export function volumesOf(measurements: readonly Measurement[]): readonly { readonly name: string; readonly mount: string | null }[] {
  return measurements.flatMap((m) => {
    const slot = VOLUME_PATTERN.exec(m.name)?.[1];
    if (slot === undefined) return [];
    const mount = measurements.find((candidate) => candidate.name === `storage.volume${slot}_mount`)?.value;
    return [{ name: m.name, mount: typeof mount === 'string' ? mount : null }];
  });
}

/**
 * The data of a chart: one shared time axis (the union of the times of its lines, oldest first) and one
 * array per line, `null` where a line has no sample. A line with no history is left out and returned
 * in `drawn` so the legend matches the data.
 */
export function chartData(
  lines: readonly LineDef[],
  series: ReadonlyMap<string, HistorySeries>,
): { readonly data: ChartData; readonly drawn: readonly LineDef[] } {
  const drawn = lines.filter((line) => (series.get(line.name)?.times.length ?? 0) > 0);
  const times = [...new Set(drawn.flatMap((line) => series.get(line.name)?.times ?? []))].sort((a, b) => a - b);
  if (times.length === 0) return { data: [], drawn: [] };
  const columns = drawn.map((line) => {
    const own = series.get(line.name);
    const byTime = new Map<number, number | null>();
    own?.times.forEach((time, index) => byTime.set(time, own.values[index] ?? null));
    return times.map((time) => byTime.get(time) ?? null);
  });
  return { data: [times, ...columns], drawn };
}
