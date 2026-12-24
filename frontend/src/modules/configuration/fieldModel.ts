// SPDX-License-Identifier: GPL-3.0-or-later

import type { ConfigField, ConfigItem } from '../../api/types';
import {
  rowProblem as instanceProblem,
  rowsFromJson as instancesFromJson,
  rowsToJson as instancesToJson,
  type InstanceRow,
} from './pipelineInstances';
import { playbackMetadata, rowProblem, rowsFromJson, rowsToJson, type PlaybackRow } from './playbackFiles';
import {
  rowProblem as remoteProblem,
  rowsFromJson as remotesFromJson,
  rowsToJson as remotesToJson,
  type RemoteSourceRow,
} from './remoteSources';
import { entriesAreComplete, type EntriesJson } from './sdrEntry';

/** The value of one row of a map editor, as its control holds it. */
export type MapValue = string | boolean | number | null;

/** One row of a map editor: the key and the value as the controls hold them. */
export interface MapRow {
  readonly key: string;
  readonly value: MapValue;
}

/**
 * What the control of a field holds: a flag, the text of the field, the rows of a list, or the rows
 * of a map.
 */
export type Draft =
  | string
  | boolean
  | readonly string[]
  | readonly MapRow[]
  | readonly PlaybackRow[]
  | readonly InstanceRow[]
  | readonly RemoteSourceRow[]
  | EntriesJson;

/**
 * How a field is edited (ADR-018): a scalar control, a list of rows, a table of keys and values, the
 * SDR device editor (task 205), the playback files editor (task 206) or the pipeline instance editor
 * (task 207). `unavailable` is a field the server did not describe well enough to edit: it is
 * said so and its stored value is kept as it is; no text is ever accepted in its place.
 */
export type Editor =
  | 'scalar'
  | 'list'
  | 'map'
  | 'sdrDevices'
  | 'playbackFiles'
  | 'pipelineInstances'
  | 'remoteSources'
  | 'retention'
  | 'publicGallery'
  | 'watermark'
  | 'metricsHistory'
  | 'unavailable';

/** Why a draft, or one of its rows, cannot be read. */
export type ParseReason =
  | 'notInteger'
  | 'emptyRow'
  | 'missingKey'
  | 'missingValue'
  | 'duplicateKey'
  | 'badFrequency'
  | 'incompleteDevice'
  | 'missingName'
  | 'duplicateName'
  | 'missingPath'
  | 'missingRate'
  | 'missingFrequency'
  | 'missingPlugin'
  | 'missingPipeline'
  | 'missingSource'
  | 'badParameter'
  | 'missingSourceId'
  | 'duplicateSourceId'
  | 'missingSourceName'
  | 'missingHost'
  | 'badPort'
  | 'badSeconds'
  | 'badDays'
  | 'badMetrics';

/** A problem of a draft: of the whole field (`row` is `null`) or of one row. */
export interface ParseProblem {
  readonly row: number | null;
  readonly reason: ParseReason;
}

export type Parsed =
  | { readonly ok: true; readonly value: unknown }
  | { readonly ok: false; readonly problems: readonly ParseProblem[] };

/** The option name of a key: `network.port` becomes `port`. */
export function optionOf(field: ConfigField): string {
  return field.key.slice(field.key.indexOf('.') + 1);
}

/** The section of a key: `network.port` becomes `network`. */
export function sectionOf(field: ConfigField): string {
  return field.key.slice(0, field.key.indexOf('.'));
}

/** The value of an option in the document the server sent. */
export function valueAt(settings: Record<string, unknown>, field: ConfigField): unknown {
  const section = settings[sectionOf(field)];
  return typeof section === 'object' && section !== null
    ? (section as Record<string, unknown>)[optionOf(field)]
    : undefined;
}

const LIST_KINDS: readonly string[] = ['networkList', 'hostNameList'];
const MAP_KINDS: readonly string[] = [
  'profileOverrides',
  'satelliteSelection',
  'satelliteFrequencyOverrides',
  'sdrDevices',
  'sdrPlaybackFiles',
  'pipelineInstances',
  'retentionPolicies',
  'enhancementRules',
];

/**
 * The switches of the easy mode of task 252, kept in the file as compatibility aliases: since task 249 the rules of
 * automatic enhanced products decide, so the form keeps their values and never shows them.
 */
export const COMPATIBILITY_KEYS: readonly string[] = [
  'images.colourFalseColour',
  'images.colourInfrared',
  'images.colourRegionFd',
  'images.colourRegionM1',
  'images.colourRegionM2',
  'images.colourWaitMinutes',
];

/** Whether the form keeps a field as it is without showing it: a field edited by its own panel, or a compatibility
 * alias (task 249). */
export function keptHidden(field: ConfigField): boolean {
  return editorOf(field) === 'retention' || COMPATIBILITY_KEYS.includes(field.key);
}

/**
 * The editor of a field, from its kind and its item metadata: a list kind is a list of rows; a map
 * kind is a table of keys and values unless its values are whole entries (SDR devices, playback
 * files, pipeline instances: tasks 205–207). A map the server sent no item metadata for (metadata
 * version 1), or the playback files without the entry options, is `unavailable`.
 */
export function editorOf(field: ConfigField): Editor {
  // The remote SDR sources (tasks 280 and 283): a table of sources with a form for the one being edited.
  if (field.kind.type === 'sdrRemoteSources') return 'remoteSources';
  if (LIST_KINDS.includes(field.kind.type)) return 'list';
  if (field.kind.type === 'sdrDevices') return 'sdrDevices';
  if (field.kind.type === 'sdrPlaybackFiles') return playbackMetadata(field) === null ? 'unavailable' : 'playbackFiles';
  if (field.kind.type === 'pipelineInstances') return 'pipelineInstances';
  // Edited by the retention panel through its own commands (task 171); the form keeps it as it is.
  if (field.kind.type === 'retentionPolicies') return 'retention';
  // Edited by the enhanced products panel through its own commands (task 249), like the retention policies.
  if (field.kind.type === 'enhancementRules') return 'retention';
  // The quality history object (task 226) has no editor yet: the form keeps it as it is, and the
  // configuration file is where it is changed (docs/operations/configuration.md).
  if (field.kind.type === 'qualityHistory') return 'retention';
  // The alert rules and the noise settings (task 311) have no editor before task 317.
  if (field.kind.type === 'alertRules' || field.kind.type === 'alertNoise' || field.kind.type === 'alertChannels') return 'retention';
  // The public gallery (task 274) is edited by its panel inside the Images form (task 390): one save for the page.
  if (field.kind.type === 'publicGallery') return 'publicGallery';
  // The watermark (task 394) is edited by its panel inside the Images form (task 396): one save for the page.
  if (field.kind.type === 'watermark') return 'watermark';
  // The metrics history (task 406) is edited by its panel inside the Monitoring form: one save for the page.
  if (field.kind.type === 'metricsHistory') return 'metricsHistory';
  // The station (task 107) is edited by the Station page of the Antenna Alignment module.
  // The orbital data (task 110) is edited as a whole by the Orbit page, which keeps the sources and the intervals.
  if (
    field.kind.type === 'station' ||
    field.kind.type === 'antennaUnit' ||
    field.kind.type === 'pointing' ||
    field.kind.type === 'orbitalData'
  ) {
    return 'retention';
  }
  if (!MAP_KINDS.includes(field.kind.type)) return 'scalar';
  const items = field.items ?? null;
  return items === null || items.key === null || items.value.kind === 'entry' ? 'unavailable' : 'map';
}

/** The value of a map entry as its control holds it. */
function rowValue(item: ConfigItem, value: unknown): MapValue {
  switch (item.kind) {
    case 'parameterValue':
      return typeof value === 'boolean' ? value : typeof value === 'number' ? String(value) : '';
    case 'frequency':
      return typeof value === 'number' ? value : null;
    case 'text':
    case 'identifier':
    case 'cidr':
    case 'hostName':
    case 'transmissionReference':
    case 'entry':
    case 'choice':
    case 'integer':
      return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
  }
}

/** The flag, text or rows a control shows for a value of the document. */
export function toDraft(field: ConfigField, value: unknown): Draft {
  switch (editorOf(field)) {
    case 'list':
      return Array.isArray(value) ? value.map(String) : [];
    case 'map': {
      const item = (field.items as NonNullable<ConfigField['items']>).value;
      if (typeof value !== 'object' || value === null) return [];
      return Object.entries(value as Record<string, unknown>).map(([key, entry]) => ({
        key,
        value: rowValue(item, entry),
      }));
    }
    case 'sdrDevices':
      return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as EntriesJson) : {};
    case 'playbackFiles':
      return rowsFromJson(value);
    case 'pipelineInstances':
      return instancesFromJson(value);
    case 'remoteSources':
      return remotesFromJson(value);
    case 'publicGallery': {
      // The days are held as the text typed; every other key stays as the document has it (hidden panel included).
      const gallery = typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as EntriesJson) : {};
      const maxAgeDays = gallery['maxAgeDays'];
      return typeof maxAgeDays === 'number' ? { ...gallery, maxAgeDays: String(maxAgeDays) } : gallery;
    }
    case 'metricsHistory': {
      // The numbers are held as the text typed, so a half-typed number is not lost; every other key stays.
      const history = typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as EntriesJson) : {};
      const out: Record<string, unknown> = { ...history };
      for (const key of ['flushMinutes', 'keepDays']) {
        const number = history[key];
        if (typeof number === 'number') out[key] = String(number);
      }
      return out;
    }
    case 'watermark':
    case 'retention':
    case 'unavailable':
      // Kept as the document has it, so saving the other options does not change it.
      return typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as EntriesJson) : {};
    case 'scalar':
      if (field.kind.type === 'boolean') return value === true;
      return typeof value === 'string' || typeof value === 'number' ? String(value) : '';
  }
}

/** Rows of a list: each trimmed; an empty row is a problem of that row, not silently dropped. */
function parseList(rows: readonly string[]): Parsed {
  const problems: ParseProblem[] = [];
  const value = rows.map((row, index) => {
    const text = row.trim();
    if (text === '') problems.push({ row: index, reason: 'emptyRow' });
    return text;
  });
  return problems.length === 0 ? { ok: true, value } : { ok: false, problems };
}

/** Whether a map key is complete: a transmission reference needs both of its parts. */
function completeKey(item: ConfigItem, key: string): boolean {
  if (key === '') return false;
  if (item.kind !== 'transmissionReference') return true;
  const at = key.indexOf('/');
  return at > 0 && at < key.length - 1;
}

/** The value of one map row, or the reason it cannot be read. */
function entryValue(item: ConfigItem, value: MapValue): { ok: true; value: unknown } | { ok: false; reason: ParseReason } {
  switch (item.kind) {
    case 'parameterValue': {
      if (typeof value === 'boolean') return { ok: true, value };
      const text = typeof value === 'string' ? value.trim() : '';
      return /^-?\d+$/.test(text) ? { ok: true, value: Number(text) } : { ok: false, reason: 'notInteger' };
    }
    case 'frequency':
      return typeof value === 'number' ? { ok: true, value } : { ok: false, reason: 'badFrequency' };
    case 'text':
    case 'identifier':
    case 'cidr':
    case 'hostName':
    case 'transmissionReference':
    case 'entry':
    case 'choice':
    case 'integer': {
      const text = typeof value === 'string' ? value.trim() : '';
      return text === '' ? { ok: false, reason: 'missingValue' } : { ok: true, value: text };
    }
  }
}

/** Rows of a map, in their order: a key is required and used once; the value has the shape of its kind. */
function parseMap(field: ConfigField, rows: readonly MapRow[]): Parsed {
  const items = field.items as NonNullable<ConfigField['items']>;
  const keyItem = items.key as ConfigItem;
  const problems: ParseProblem[] = [];
  const value: Record<string, unknown> = {};
  rows.forEach((row, index) => {
    const key = row.key.trim();
    if (!completeKey(keyItem, key)) {
      problems.push({ row: index, reason: 'missingKey' });
      return;
    }
    if (Object.hasOwn(value, key)) {
      problems.push({ row: index, reason: 'duplicateKey' });
      return;
    }
    const entry = entryValue(items.value, row.value);
    if (entry.ok) value[key] = entry.value;
    else problems.push({ row: index, reason: entry.reason });
  });
  return problems.length === 0 ? { ok: true, value } : { ok: false, problems };
}

/**
 * The value a control's draft stands for. Only the shape is checked here (a whole number, a filled
 * row, a key used once); every rule about limits and formats is the server's, which answers with
 * the problems by field and row.
 */
export function fromDraft(field: ConfigField, draft: Draft): Parsed {
  if (typeof draft === 'boolean') return { ok: true, value: draft };
  const editor = editorOf(field);
  if (editor === 'sdrDevices') {
    // The devices are edited as the JSON the server stores; only an entry the form could not
    // complete (a number the receiver does not accept) is refused here.
    const entries = draft as EntriesJson;
    return entriesAreComplete(entries)
      ? { ok: true, value: entries }
      : { ok: false, problems: [{ row: null, reason: 'incompleteDevice' }] };
  }
  if (editor === 'playbackFiles') {
    const rows = draft as readonly PlaybackRow[];
    const problems: ParseProblem[] = [];
    rows.forEach((row, index) => {
      const reason = rowProblem(row, rows, index);
      if (reason !== null) problems.push({ row: index, reason });
    });
    return problems.length === 0 ? { ok: true, value: rowsToJson(rows) } : { ok: false, problems };
  }
  if (editor === 'pipelineInstances') {
    const rows = draft as readonly InstanceRow[];
    const problems: ParseProblem[] = [];
    rows.forEach((row, index) => {
      const reason = instanceProblem(row, rows, index);
      if (reason !== null) problems.push({ row: index, reason });
    });
    return problems.length === 0 ? { ok: true, value: instancesToJson(rows) } : { ok: false, problems };
  }
  if (editor === 'remoteSources') {
    const rows = draft as readonly RemoteSourceRow[];
    const problems: ParseProblem[] = [];
    rows.forEach((row, index) => {
      const reason = remoteProblem(row, rows, index);
      if (reason !== null) problems.push({ row: index, reason });
    });
    return problems.length === 0 ? { ok: true, value: remotesToJson(rows) } : { ok: false, problems };
  }
  if (editor === 'publicGallery') {
    const gallery = draft as EntriesJson;
    const text = gallery['maxAgeDays'];
    if (typeof text !== 'string') return { ok: true, value: gallery };
    const days = /^\d{1,3}$/.test(text.trim()) ? Number(text.trim()) : 0;
    if (days < 1 || days > 365) return { ok: false, problems: [{ row: null, reason: 'badDays' }] };
    const title = gallery['title'];
    return { ok: true, value: { ...gallery, maxAgeDays: days, ...(typeof title === 'string' ? { title: title.trim() } : {}) } };
  }
  if (editor === 'metricsHistory') {
    const history = draft as EntriesJson;
    const out: Record<string, unknown> = { ...history };
    for (const key of ['flushMinutes', 'keepDays']) {
      const text = history[key];
      if (typeof text !== 'string') continue;
      // The station checks the range; here only that a whole number was typed.
      if (!/^\d{1,4}$/.test(text.trim())) return { ok: false, problems: [{ row: null, reason: 'badMetrics' }] };
      out[key] = Number(text.trim());
    }
    return { ok: true, value: out };
  }
  // The panel holds the numbers as numbers and the station checks every rule: nothing to parse here.
  if (editor === 'unavailable' || editor === 'retention' || editor === 'watermark') return { ok: true, value: draft };
  if (Array.isArray(draft)) {
    if (editor === 'list') return parseList(draft as readonly string[]);
    return parseMap(field, draft as readonly MapRow[]);
  }
  const text = draft as string;
  if (field.kind.type === 'integer') {
    const trimmed = text.trim();
    return /^-?\d+$/.test(trimmed)
      ? { ok: true, value: Number(trimmed) }
      : { ok: false, problems: [{ row: null, reason: 'notInteger' }] };
  }
  return { ok: true, value: text.trim() };
}

/** Longest key the server echoes in a problem path, in characters (`MAX_KEY_CHARS` of `swr-config`). */
const MAX_PATH_KEY_CHARS = 64;

/**
 * The field and the row a problem path of the server belongs to: `network.allowedHosts[2]` is row
 * 2 of `network.allowedHosts`; `processing.profileOverrides.fftMaxSize` is the row with that key
 * (the server cuts keys at 64 characters). A key that no row has belongs to the field. `null` when no field of the form matches.
 */
export function locateProblem(
  path: string,
  fields: readonly ConfigField[],
  drafts: Readonly<Record<string, Draft>>,
): { readonly field: string; readonly row: number | null } | null {
  for (const field of fields) {
    if (path === field.key) return { field: field.key, row: null };
    const index = /^\[(\d+)\]$/.exec(path.slice(field.key.length));
    if (path.startsWith(field.key) && index !== null) {
      return { field: field.key, row: Number(index[1]) };
    }
    if (path.startsWith(`${field.key}.`)) {
      const draft = drafts[field.key];
      if (editorOf(field) !== 'map' || !Array.isArray(draft)) return { field: field.key, row: null };
      const key = path.slice(field.key.length + 1);
      // The server counts Unicode scalar values (`chars()`), which `Array.from` yields.
      const row = (draft as readonly MapRow[]).findIndex(
        (entry) => Array.from(entry.key.trim()).slice(0, MAX_PATH_KEY_CHARS).join('') === key,
      );
      return { field: field.key, row: row === -1 ? null : row };
    }
  }
  return null;
}

/**
 * The field and the path inside it that a problem of the server belongs to, for the fields whose
 * entries are edited whole (the SDR devices, the playback files, the pipeline instances and the public gallery): `sdr.devices.airspy:sn:A.settings.gain` is
 * `settings.gain` of the entry `airspy:sn:A` of `sdr.devices`. `null` for any other path.
 */
export function locateDetail(
  path: string,
  fields: readonly ConfigField[],
): { readonly field: string; readonly sub: string } | null {
  for (const field of fields) {
    if (
      ['sdrDevices', 'playbackFiles', 'pipelineInstances', 'remoteSources', 'publicGallery'].includes(editorOf(field)) &&
      path.startsWith(`${field.key}.`)
    ) {
      return { field: field.key, sub: path.slice(field.key.length + 1) };
    }
  }
  return null;
}

/** Whether two values of the document are the same (documents are plain JSON). */
export function sameValue(a: unknown, b: unknown): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}
