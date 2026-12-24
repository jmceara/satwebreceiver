// SPDX-License-Identifier: GPL-3.0-or-later

import type { SeriesList } from '../../api/metricsHistory';

/** A numeric measurement of the station: recorded, or left out for one of the two reasons. */
export interface KnownSeries {
  readonly name: string;
  readonly state: 'kept' | 'cap' | 'notSelected';
}

/** Whether an entry of the choice (a name, or a prefix that ends with a point) selects a measurement, as the station reads it. */
export function selects(entry: string, name: string): boolean {
  return entry === name || (entry.endsWith('.') && name.startsWith(entry));
}

/** Every numeric measurement the station told of, by name. */
export function knownSeries(list: SeriesList): readonly KnownSeries[] {
  const states = new Map<string, KnownSeries['state']>();
  for (const series of list.series) if (series.kept !== false) states.set(series.name, 'kept');
  for (const series of list.leftOut ?? []) states.set(series.name, series.reason);
  return [...states].map(([name, state]) => ({ name, state })).sort((a, b) => (a.name < b.name ? -1 : 1));
}

/** The measurements by the first part of their name (`pipeline`, `cpu`...). */
export function groupsOf(known: readonly KnownSeries[]): readonly (readonly [string, readonly KnownSeries[]])[] {
  const groups = new Map<string, KnownSeries[]>();
  for (const series of known) {
    const group = series.name.split('.')[0] ?? series.name;
    const members = groups.get(group);
    if (members === undefined) groups.set(group, [series]);
    else members.push(series);
  }
  return [...groups];
}

/**
 * The entries after ticking or unticking `names`. A prefix that loses one of its measurements becomes the names of the
 * others; every other entry stays as it was written.
 */
export function setChosen(
  entries: readonly string[],
  known: readonly KnownSeries[],
  names: readonly string[],
  on: boolean,
): readonly string[] {
  if (on) return [...entries, ...names.filter((name) => !entries.some((entry) => selects(entry, name)))];
  const out: string[] = [];
  for (const entry of entries) {
    if (names.includes(entry)) continue;
    const left =
      entry.endsWith('.') && names.some((name) => selects(entry, name))
        ? known.map((series) => series.name).filter((name) => selects(entry, name) && !names.includes(name))
        : [entry];
    for (const name of left) if (!out.includes(name)) out.push(name);
  }
  return out;
}
