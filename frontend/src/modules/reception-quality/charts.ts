// SPDX-License-Identifier: GPL-3.0-or-later

import type { ChartData, ChartSeriesKind } from '../../components/TimeSeriesChart';
import type { TranslationKey } from '../../i18n/catalog';

/**
 * The charts of the Reception Quality screen, one for each item of the requirement
 * (docs/requirements/dashboard.md#reception-quality-history). The measurement names are the
 * coverage table of docs/modules/app.md ("Quality history", task 226): an item the monitor does not
 * publish has no series, so its card says so instead of drawing something.
 */

export interface ChartSeriesDef {
  /** Name of the monitor measurement. */
  readonly name: string;
  readonly labelKey: TranslationKey;
  /** Token of `styles/tokens.css`. */
  readonly color: string;
  readonly kind: ChartSeriesKind;
  /** `rate`: the measurement is a cumulative count and the chart shows its rate of change per second. */
  readonly transform?: 'rate';
  /** The value of a point to draw: the mean of the interval (default) or the last value (a count). */
  readonly field?: 'mean' | 'last';
}

export interface ChartDef {
  readonly id: string;
  readonly titleKey: TranslationKey;
  readonly helpKey: TranslationKey;
  /** Unit symbol of the values drawn; empty for none. */
  readonly unit: string;
  readonly series: readonly ChartSeriesDef[];
  /** The measurement names the chart needs; empty when nothing is published for it. */
  readonly names: readonly string[];
  /** What the chart cannot show of its item (a figure that is not published); optional. */
  readonly noteKey?: TranslationKey;
  readonly yRange?: readonly [number | null, number | null];
}

function chart(def: Omit<ChartDef, 'names'>): ChartDef {
  return { ...def, names: def.series.map((entry) => entry.name) };
}

export const CHARTS: readonly ChartDef[] = [
  chart({
    id: 'lock',
    titleKey: 'receptionQuality.charts.lock.title',
    helpKey: 'receptionQuality.charts.lock.help',
    unit: '',
    series: [{ name: 'pipeline.locked', labelKey: 'receptionQuality.charts.lock.series', color: '--acc-success', kind: 'line', field: 'mean' }],
    noteKey: 'receptionQuality.charts.lock.note',
    yRange: [0, 1],
  }),
  chart({
    id: 'carrier',
    titleKey: 'receptionQuality.charts.carrier.title',
    helpKey: 'receptionQuality.charts.carrier.help',
    unit: 'Hz',
    series: [{ name: 'pipeline.carrier_offset_hz', labelKey: 'receptionQuality.charts.carrier.series', color: '--acc-info', kind: 'band' }],
  }),
  chart({
    id: 'viterbi',
    titleKey: 'receptionQuality.charts.viterbi.title',
    helpKey: 'receptionQuality.charts.viterbi.help',
    unit: '%',
    series: [
      { name: 'pipeline.channel_error_rate_percent', labelKey: 'receptionQuality.charts.viterbi.series', color: '--acc-attention', kind: 'band' },
    ],
    noteKey: 'receptionQuality.charts.viterbi.note',
    yRange: [0, null],
  }),
  chart({
    id: 'reedSolomon',
    titleKey: 'receptionQuality.charts.reedSolomon.title',
    helpKey: 'receptionQuality.charts.reedSolomon.help',
    unit: '/s',
    series: [
      {
        name: 'pipeline.rs_octets_corrected',
        labelKey: 'receptionQuality.charts.reedSolomon.corrected',
        color: '--acc-success',
        kind: 'line',
        transform: 'rate',
        field: 'last',
      },
    ],
    noteKey: 'receptionQuality.charts.reedSolomon.note',
    yRange: [0, null],
  }),
  chart({
    id: 'frames',
    titleKey: 'receptionQuality.charts.frames.title',
    helpKey: 'receptionQuality.charts.frames.help',
    unit: '/s',
    series: [
      {
        name: 'pipeline.frames_decoded',
        labelKey: 'receptionQuality.charts.frames.series',
        color: '--acc-success',
        kind: 'line',
        transform: 'rate',
        field: 'last',
      },
    ],
    yRange: [0, null],
  }),
  chart({
    id: 'packetsLost',
    titleKey: 'receptionQuality.charts.packetsLost.title',
    helpKey: 'receptionQuality.charts.packetsLost.help',
    unit: '',
    series: [
      { name: 'pipeline.packets_lost', labelKey: 'receptionQuality.charts.packetsLost.series', color: '--acc-error', kind: 'line', field: 'last' },
    ],
    noteKey: 'receptionQuality.charts.packetsLost.note',
    yRange: [0, null],
  }),
  chart({
    id: 'snr',
    titleKey: 'receptionQuality.charts.snr.title',
    helpKey: 'receptionQuality.charts.snr.help',
    unit: 'dB',
    series: [{ name: 'pipeline.mer_db', labelKey: 'receptionQuality.charts.snr.series', color: '--acc-info', kind: 'band' }],
    noteKey: 'receptionQuality.charts.snr.note',
  }),
  chart({
    id: 'sampleLoss',
    titleKey: 'receptionQuality.charts.sampleLoss.title',
    helpKey: 'receptionQuality.charts.sampleLoss.help',
    unit: '',
    series: [
      { name: 'reception.sample_loss', labelKey: 'receptionQuality.charts.sampleLoss.lost', color: '--acc-error', kind: 'line', field: 'last' },
      { name: 'reception.buffer_overruns', labelKey: 'receptionQuality.charts.sampleLoss.overruns', color: '--acc-attention', kind: 'line', field: 'last' },
    ],
    yRange: [0, null],
  }),
];

/** Every distinct measurement name the charts need, in order: one request serves them all. */
export function namesOf(charts: readonly ChartDef[]): readonly string[] {
  return [...new Set(charts.flatMap((entry) => entry.names))];
}

/** A point of a series, times in seconds since the epoch. */
export interface QualityValue {
  readonly time: number;
  readonly min: number | null;
  readonly mean: number | null;
  readonly max: number | null;
  readonly last: number | null;
}

/** The rate of change per second of a cumulative count; a reset (a smaller count) or a gap is `null`. */
export function ratesOf(values: readonly { readonly time: number; readonly value: number | null }[]): (number | null)[] {
  return values.map((entry, index) => {
    const before = values[index - 1];
    if (before === undefined || before.value === null || entry.value === null) return null;
    const seconds = entry.time - before.time;
    const difference = entry.value - before.value;
    return seconds > 0 && difference >= 0 ? difference / seconds : null;
  });
}

/**
 * The arrays of `TimeSeriesChart` for a chart: the union of the times of its series, then one array
 * for each series (three for a band: mean, minimum, maximum). A series without a point at a time has
 * `null` there. An empty chart has no data.
 */
export function chartData(def: ChartDef, values: ReadonlyMap<string, readonly QualityValue[]>): ChartData {
  const times = [...new Set(def.series.flatMap((entry) => (values.get(entry.name) ?? []).map((point) => point.time)))].sort(
    (a, b) => a - b,
  );
  if (times.length === 0) return [];
  const columns: (number | null)[][] = [times];
  for (const entry of def.series) {
    const own = [...(values.get(entry.name) ?? [])].sort((a, b) => a.time - b.time);
    const at = new Map<number, number | null>();
    const field = entry.field ?? 'mean';
    if (entry.transform === 'rate') {
      const rates = ratesOf(own.map((point) => ({ time: point.time, value: point[field] })));
      own.forEach((point, index) => at.set(point.time, rates[index] ?? null));
      columns.push(times.map((time) => at.get(time) ?? null));
    } else if (entry.kind === 'band') {
      const byTime = new Map(own.map((point) => [point.time, point] as const));
      for (const pick of ['mean', 'min', 'max'] as const) {
        columns.push(times.map((time) => byTime.get(time)?.[pick] ?? null));
      }
    } else {
      for (const point of own) at.set(point.time, point[field]);
      columns.push(times.map((time) => at.get(time) ?? null));
    }
  }
  return columns;
}

/** The newest value of the first series of the chart; `null` when it has none. */
export function currentOf(data: ChartData): number | null {
  const column = data[1];
  if (column === undefined) return null;
  for (let index = column.length - 1; index >= 0; index -= 1) {
    const value = column[index];
    if (value !== null && value !== undefined) return value;
  }
  return null;
}
