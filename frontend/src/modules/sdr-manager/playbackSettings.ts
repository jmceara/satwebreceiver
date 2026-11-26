// SPDX-License-Identifier: GPL-3.0-or-later

import type { I18n } from '../../i18n/context';
import type { SettingField, SettingsGroup } from '../../shared/collection';
import { rowProblem, rowsToJson, type PlaybackMetadata, type PlaybackOption, type PlaybackRow } from '../configuration/playbackFiles';

/**
 * The Settings of a raw IQ file in the Receivers screen (task 328): the entry of `sdr.playbackFiles`
 * the dialog of Configuration → SDR used to edit, as one group of fields. No component state and no
 * JSX; the formats and limits come from the metadata the server describes for the field.
 */

export type PlaybackTexts = Pick<I18n, 't' | 'formatNumber'>;

/** The identifier of a declared file in the device list and in the routes: the file driver's `file:sn:<name>`. */
const PREFIX = 'file:sn:';

export function playbackDeviceId(name: string): string {
  return `${PREFIX}${name}`;
}

/** The name of the declared file a device identifier stands for; `null` for any other receiver. */
export function playbackNameOf(id: string): string | null {
  return id.startsWith(PREFIX) ? id.slice(PREFIX.length) : null;
}

const FILE = 'file:';

/** The name of each field in a change, by the option of the entry it edits. */
export const PLAYBACK_FIELDS: Readonly<Record<PlaybackOption, string>> = {
  path: `${FILE}path`,
  format: `${FILE}format`,
  sampleRate: `${FILE}sampleRate`,
  frequencyHz: `${FILE}frequencyHz`,
};

export interface PlaybackInput {
  readonly rows: readonly PlaybackRow[];
  /** The row of the chosen file. */
  readonly index: number;
  readonly metadata: PlaybackMetadata;
}

function inRange(value: number, minimum: number | null, maximum: number | null): boolean {
  return (minimum === null || value >= minimum) && (maximum === null || value <= maximum);
}

/** A number typed in the field, or `null` when it is not one. */
function asNumber(value: unknown): number | null {
  if (typeof value === 'number') return Number.isFinite(value) ? value : null;
  if (typeof value !== 'string' || value.trim() === '') return null;
  const parsed = Number(value.trim().replace(',', '.'));
  return Number.isFinite(parsed) ? parsed : null;
}

/** A text typed in a field; empty for anything else. */
function asText(value: unknown): string {
  return typeof value === 'string' ? value : '';
}

/** The group *File* of a raw IQ file: path, sample format, sample rate and center frequency. */
export function playbackSettingsGroups({ rows, index, metadata }: PlaybackInput, { t, formatNumber }: PlaybackTexts): SettingsGroup[] {
  const row = rows[index];
  if (row === undefined) return [];
  const formats = metadata.format.values ?? [];
  const rate = metadata.sampleRate;
  const frequency = metadata.frequencyHz;
  const rateRange = t('configuration.playback.range', { minimum: formatNumber(rate.minimum ?? 0), maximum: formatNumber(rate.maximum ?? 0) });
  const field = (option: PlaybackOption, rest: Omit<SettingField, 'key' | 'option' | 'mode'>): SettingField => ({
    key: `sdr.receiver.file.${option}`,
    option: PLAYBACK_FIELDS[option],
    mode: 'advanced',
    ...rest,
  });
  const fields: SettingField[] = [
    {
      key: 'sdr.receiver.file.name',
      option: `${FILE}name`,
      mode: 'advanced',
      label: t('configuration.playback.name'),
      help: t('receivers.file.nameFixed'),
      control: { type: 'choice', choices: [{ value: row.name, label: row.name }] },
      value: row.name,
    },
    field('path', {
      label: t('configuration.playback.path'),
      help: t('configuration.playback.pathHelp'),
      control: { type: 'text' },
      value: row.path,
      check: (value) => (String(value).trim() === '' ? t('configuration.parse.missingPath') : undefined),
    }),
    field('format', {
      label: t('configuration.playback.format'),
      help: t('configuration.playback.formatHelp'),
      control: {
        type: 'choice',
        choices: [...(formats.includes(row.format) ? [] : [{ value: row.format, label: row.format === '' ? '—' : row.format }]), ...formats.map((format) => ({ value: format, label: format }))],
      },
      value: row.format,
    }),
    field('sampleRate', {
      label: t('configuration.playback.sampleRate'),
      help: `${t('configuration.playback.sampleRateHelp')} ${rateRange}`,
      control: { type: 'number', unit: 'S/s', min: rate.minimum ?? undefined, max: rate.maximum ?? undefined, step: 1 },
      value: row.sampleRate ?? '',
      check: (value) => {
        const number = asNumber(value);
        if (number === null || !Number.isInteger(number)) return t('configuration.parse.missingRate');
        return inRange(number, rate.minimum, rate.maximum) ? undefined : rateRange;
      },
    }),
    field('frequencyHz', {
      label: t('configuration.playback.frequency'),
      help: t('configuration.playback.frequencyHelp'),
      control: { type: 'number', unit: 'MHz' },
      value: row.frequencyHz === null ? '' : row.frequencyHz / 1e6,
      check: (value) => {
        const number = asNumber(value);
        if (number === null) return t('configuration.parse.missingFrequency');
        const hertz = Math.round(number * 1e6);
        return hertz < 0 || (frequency.maximum !== null && hertz > frequency.maximum) ? t('configuration.parse.missingFrequency') : undefined;
      },
    }),
  ];
  return [{ id: 'file', label: t('receivers.group.file'), fields }];
}

/** Why a change cannot be applied: the row it would make is not one the form accepts. */
export type PlaybackApplied =
  | { readonly ok: true; readonly changes: Readonly<Record<string, unknown>> }
  | { readonly ok: false; readonly reason: 'missingName' | 'duplicateName' | 'missingPath' | 'missingRate' | 'missingFrequency' };

/** The save of `sdr.playbackFiles` with the changed fields of this file written back to its entry. */
export function applyPlaybackChanges(
  { rows, index }: Pick<PlaybackInput, 'rows' | 'index'>,
  option: string,
  changes: Readonly<Record<string, unknown>>,
): PlaybackApplied {
  const row = rows[index];
  if (row === undefined) return { ok: false, reason: 'missingName' };
  const has = (name: string) => Object.hasOwn(changes, name);
  let next: PlaybackRow = row;
  if (has(PLAYBACK_FIELDS.path)) next = { ...next, path: asText(changes[PLAYBACK_FIELDS.path]) };
  if (has(PLAYBACK_FIELDS.format)) next = { ...next, format: asText(changes[PLAYBACK_FIELDS.format]) };
  if (has(PLAYBACK_FIELDS.sampleRate)) next = { ...next, sampleRate: asNumber(changes[PLAYBACK_FIELDS.sampleRate]) };
  if (has(PLAYBACK_FIELDS.frequencyHz)) {
    const mhz = asNumber(changes[PLAYBACK_FIELDS.frequencyHz]);
    next = { ...next, frequencyHz: mhz === null ? null : Math.round(mhz * 1e6) };
  }
  const updated = rows.map((current, at) => (at === index ? next : current));
  const reason = rowProblem(next, updated, index);
  if (reason !== null) return { ok: false, reason };
  return { ok: true, changes: { [option]: rowsToJson(updated) } };
}

/**
 * The problems of the server about this file (`<name>.path`, `<name>.sampleRate`…) on the fields of
 * its group; whatever belongs to no field is returned as text.
 */
export function placePlaybackProblems(
  details: Readonly<Record<string, Readonly<Record<string, string>>>>,
  name: string,
  option: string,
): { readonly details: Record<string, Record<string, string>>; readonly rest: readonly string[] } {
  const placed: Record<string, Record<string, string>> = {};
  const rest: string[] = [];
  const own = details[`sdr.${option}`];
  const known = Object.keys(PLAYBACK_FIELDS) as PlaybackOption[];
  for (const [path, message] of Object.entries(own ?? {})) {
    const inner = path.startsWith(`${name}.`) ? path.slice(name.length + 1) : null;
    const hit = inner === null ? undefined : known.find((key) => inner === key);
    if (hit === undefined) rest.push(message);
    else (placed[PLAYBACK_FIELDS[hit]] ??= {})[''] ??= message;
  }
  for (const [key, inner] of Object.entries(details)) {
    if (key !== `sdr.${option}`) rest.push(...Object.values(inner));
  }
  return { details: placed, rest };
}

/** The names of the receptions (`pipelines.instances`) that read this raw IQ file. */
export function instancesUsingFile(instances: unknown, name: string): string[] {
  if (typeof instances !== 'object' || instances === null || Array.isArray(instances)) return [];
  return Object.entries(instances as Record<string, unknown>)
    .filter(([, instance]) => {
      const source = typeof instance === 'object' && instance !== null ? (instance as Record<string, unknown>)['source'] : undefined;
      return typeof source === 'object' && source !== null && (source as Record<string, unknown>)['file'] === name;
    })
    .map(([instance]) => instance);
}
