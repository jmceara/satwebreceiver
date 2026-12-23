// SPDX-License-Identifier: GPL-3.0-or-later

import type { HistoryEntry, ProductStatus } from '../../api/types';

/** A mark a value carries. */
export type RowMark = 'fallback' | 'truncated' | 'replaced';

/** One line of the metadata panel: a label and a value (`null` when not available), both text. */
export interface MetadataRow {
  readonly key: string;
  readonly label: string;
  readonly value: string | null;
  readonly marks: readonly RowMark[];
}

export interface MetadataSection {
  readonly id: string;
  readonly title: string;
  /** What to say when the section has no row. */
  readonly empty: string;
  readonly rows: readonly MetadataRow[];
}

/**
 * The sections that have a label or a value containing `filter` (case-insensitive). With no filter
 * every section is kept, including the empty ones; with a filter only the sections with a match, and
 * only their matching rows.
 */
export function filterSections(sections: readonly MetadataSection[], filter: string): readonly MetadataSection[] {
  const needle = filter.trim().toLowerCase();
  if (needle === '') return sections;
  return sections
    .map((section) => ({
      ...section,
      rows: section.rows.filter(
        (row) => row.label.toLowerCase().includes(needle) || (row.value !== null && row.value.toLowerCase().includes(needle)),
      ),
    }))
    .filter((section) => section.rows.length > 0);
}

const STATUSES: readonly string[] = ['complete', 'incomplete', 'in_progress', 'unknown', 'reduced'];
/** The fields of a detail that hold a reception status. */
const STATUS_FIELDS: readonly string[] = ['status', 'from', 'to'];

function asText(value: unknown): string {
  if (typeof value === 'string') return value;
  if (typeof value === 'number' || typeof value === 'boolean') return String(value);
  return JSON.stringify(value);
}

/**
 * The detail of an entry as name and text pairs, in the order the server sent them. A status
 * (`status`, `from`, `to`) is shown in the words of the interface; everything else is shown as stored.
 */
export function historyDetail(entry: HistoryEntry, status: (name: ProductStatus) => string): readonly (readonly [string, string])[] {
  return Object.entries(entry.detail).map(([name, value]) => {
    const text = asText(value);
    return [name, STATUS_FIELDS.includes(name) && STATUSES.includes(text) ? status(text as ProductStatus) : text] as const;
  });
}
