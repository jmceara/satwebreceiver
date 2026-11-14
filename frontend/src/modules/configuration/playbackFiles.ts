// SPDX-License-Identifier: GPL-3.0-or-later

import type { ConfigField, ConfigItem } from '../../api/types';

/**
 * The model of `sdr.playbackFiles` as its editor holds it (task 206): one row per declared raw IQ
 * file. No component state and no JSX; the formats and the limits are those the server describes
 * in the metadata of the field, never lists of this file.
 */

/** One declared file as the controls hold it; a number the form could not read is `null`. */
export interface PlaybackRow {
  readonly name: string;
  readonly path: string;
  readonly format: string;
  readonly sampleRate: number | null;
  readonly frequencyHz: number | null;
}

/** The names of the options of an entry, as the server stores them. */
export type PlaybackOption = 'path' | 'format' | 'sampleRate' | 'frequencyHz';

/** What the server says about each option of an entry, and the limits of the field. */
export type PlaybackMetadata = Readonly<Record<PlaybackOption, ConfigItem>> & {
  /** The longest name accepted, in bytes. */
  readonly nameMaxLength: number | null;
  /** The most files accepted. */
  readonly maxItems: number | null;
};

const OPTIONS: readonly PlaybackOption[] = ['path', 'format', 'sampleRate', 'frequencyHz'];

/** The metadata of the playback options, or `null` when the server did not send them. */
export function playbackMetadata(field: ConfigField): PlaybackMetadata | null {
  const options = field.items?.value.options;
  if (options === undefined) return null;
  const found: Partial<Record<PlaybackOption, ConfigItem>> = {};
  for (const option of OPTIONS) {
    const item = options.find((entry) => entry.name === option)?.item;
    if (item === undefined) return null;
    found[option] = item;
  }
  return {
    ...(found as Record<PlaybackOption, ConfigItem>),
    nameMaxLength: field.items?.key?.maxLength ?? null,
    maxItems: field.maxItems,
  };
}

/** The rows a control shows for the stored object, in the order of the file. */
export function rowsFromJson(value: unknown): PlaybackRow[] {
  if (typeof value !== 'object' || value === null || Array.isArray(value)) return [];
  return Object.entries(value as Record<string, unknown>).map(([name, entry]) => {
    const file = typeof entry === 'object' && entry !== null ? (entry as Record<string, unknown>) : {};
    const number = (option: unknown) => (typeof option === 'number' ? option : null);
    return {
      name,
      path: typeof file['path'] === 'string' ? file['path'] : '',
      format: typeof file['format'] === 'string' ? file['format'] : '',
      sampleRate: number(file['sampleRate']),
      frequencyHz: number(file['frequencyHz']),
    };
  });
}

/** A new row: the first format the server lists, nothing else filled in. */
export function emptyRow(metadata: PlaybackMetadata): PlaybackRow {
  return { name: '', path: '', format: metadata.format.values?.[0] ?? '', sampleRate: null, frequencyHz: null };
}

/** Why a row cannot be saved as it is. */
export type RowReason = 'missingName' | 'duplicateName' | 'missingPath' | 'missingRate' | 'missingFrequency';

/** The first thing that stops a row from being saved: its name, its path or a number. */
export function rowProblem(row: PlaybackRow, rows: readonly PlaybackRow[], index: number): RowReason | null {
  const name = row.name.trim();
  if (name === '') return 'missingName';
  if (rows.some((other, at) => at !== index && other.name.trim() === name)) return 'duplicateName';
  if (row.path.trim() === '') return 'missingPath';
  if (row.sampleRate === null) return 'missingRate';
  if (row.frequencyHz === null) return 'missingFrequency';
  return null;
}

/** The object the server stores for these rows; the caller checked them with `rowProblem`. */
export function rowsToJson(rows: readonly PlaybackRow[]): Record<string, unknown> {
  return Object.fromEntries(
    rows.map((row) => [
      row.name.trim(),
      { path: row.path.trim(), format: row.format, sampleRate: row.sampleRate, frequencyHz: row.frequencyHz },
    ]),
  );
}
