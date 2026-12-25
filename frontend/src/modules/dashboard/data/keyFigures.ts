// SPDX-License-Identifier: GPL-3.0-or-later

import type { HistoryPoint, SeriesHistory } from '../../../api/metricsHistory';
import { lossShare, PACKET_LOSS, PACKET_LOSS_SOURCES } from './packetLoss';

/** The key figures of style A (task 412): the value now, and the one of an hour before to compare it with. */

export const HOUR_S = 3_600;
/** What *now* is for a share, and the time around the hour before whose mean a level is compared with. */
export const WINDOW_S = 300;

export interface KeyFigure {
  readonly value: number | null;
  readonly before: number | null;
}

/** The increase of a counter after `from` and up to `to`; a counter that went back was reset and that step is left out. */
export function increaseBetween(points: readonly HistoryPoint[], from: number, to: number): number | null {
  let total: number | null = null;
  let previous: number | null = null;
  for (const [time, , , , last] of points) {
    if (time > to) break;
    if (last !== null) {
      if (previous !== null && time > from && last >= previous) total = (total ?? 0) + last - previous;
      previous = last;
    }
  }
  return total;
}

export function meanBetween(points: readonly HistoryPoint[], from: number, to: number): number | null {
  const present = points.flatMap(([time, , mean]) => (time > from && time <= to && mean !== null ? [mean] : []));
  return present.length === 0 ? null : present.reduce((sum, value) => sum + value, 0) / present.length;
}

/** The figure of a measurement: a counter over the last hour, the packet loss over the last minutes, anything else as it is now. */
export function keyFigure(name: string, series: ReadonlyMap<string, SeriesHistory>, live: number | null): KeyFigure {
  if (name === PACKET_LOSS) {
    const [received, lost] = PACKET_LOSS_SOURCES.map((source) => series.get(source)?.points ?? []);
    const end = received?.at(-1)?.[0] ?? 0;
    const share = (to: number) => lossShare(increaseBetween(received ?? [], to - WINDOW_S, to), increaseBetween(lost ?? [], to - WINDOW_S, to));
    return { value: share(end), before: share(end - HOUR_S) };
  }
  const history = series.get(name);
  const points = history?.points ?? [];
  const end = points.at(-1)?.[0] ?? 0;
  if (history?.kind === 'counter') return { value: increaseBetween(points, end - HOUR_S, end), before: increaseBetween(points, end - 2 * HOUR_S, end - HOUR_S) };
  return { value: live ?? history?.latest?.value ?? null, before: meanBetween(points, end - HOUR_S - WINDOW_S, end - HOUR_S) };
}

/** The decimals of a figure, whether more of it is better, and from what change on that is worth a colour (approved mockup). */
interface FigureStyle {
  readonly digits: number;
  readonly good: 1 | -1 | 0;
  readonly notable: number;
}
const STYLES: Readonly<Record<string, FigureStyle>> = {
  'pipeline.snr_db': { digits: 2, good: 1, notable: 0.5 },
  'pipeline.mer_db': { digits: 2, good: 1, notable: 0.5 },
  'pipeline.signal_level_dbfs': { digits: 2, good: 0, notable: Infinity },
  [PACKET_LOSS]: { digits: 1, good: -1, notable: 3 },
  'pipeline.images_received': { digits: 0, good: 1, notable: 5 },
  'cpu.usage_percent': { digits: 1, good: -1, notable: 10 },
  'memory.used_percent': { digits: 1, good: -1, notable: 5 },
  'temperature.cpu_celsius': { digits: 1, good: -1, notable: 5 },
  'storage.volume0_used_percent': { digits: 1, good: -1, notable: 2 },
};

export function digitsOf(name: string): number | null {
  return STYLES[name]?.digits ?? null;
}

export type Change = { readonly direction: 'up' | 'down' | 'steady'; readonly amount: number; readonly tone: 'good' | 'bad' | null };

export function changeOf(name: string, { value, before }: KeyFigure): Change | null {
  if (value === null || before === null) return null;
  const style = STYLES[name];
  const amount = value - before;
  if (Math.abs(amount) < 0.5 * 10 ** -(style?.digits ?? 2)) return { direction: 'steady', amount: 0, tone: null };
  const up = amount > 0;
  const tone = style === undefined || style.good === 0 || Math.abs(amount) < style.notable ? null : up === (style.good === 1) ? 'good' : 'bad';
  return { direction: up ? 'up' : 'down', amount: Math.abs(amount), tone };
}

/** The moments at which a counter grew, with how much: where the lock was lost. */
export function risesOf(history: SeriesHistory | undefined): readonly { readonly time: number; readonly count: number }[] {
  const rises: { time: number; count: number }[] = [];
  let previous: number | null = null;
  for (const [time, , , , last] of history?.points ?? []) {
    if (last === null) continue;
    if (previous !== null && last > previous) rises.push({ time, count: last - previous });
    previous = last;
  }
  return rises;
}
