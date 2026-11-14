// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  SdrCapabilities,
  SdrDeviceSetting,
  SdrGainModel,
  SdrValueSet,
} from '../../api/types';

/**
 * The model of one entry of `sdr.devices` as the device form edits it, and everything the form
 * derives from the capabilities of the device. No component state and no JSX here: the entry is
 * read from and written to the JSON the server stores, and every limit comes from the
 * capabilities the driver reported, never from the model of the receiver.
 */

/** Center frequency a new receiver setting starts from when the receiver can tune it: GOES HRIT. */
export const DEFAULT_FREQUENCY_HZ = 1_694_100_000;
/** Sample rate a new receiver setting starts near, in samples per second (the GOES HRIT rate). */
export const DEFAULT_SAMPLE_RATE = 3_000_000;
/** The reconnection policy of a device with none stored (`docs/operations/configuration.md`). */
export const DEFAULT_RECONNECT = { enabled: true, initialIntervalMs: 1_000, maxIntervalMs: 30_000 } as const;

export interface ReconnectDraft {
  readonly enabled: boolean;
  /** `null` while the field holds something that is not a number the server accepts. */
  readonly initialIntervalMs: number | null;
  readonly maxIntervalMs: number | null;
}

/** One gain stage: its level in decibels or as an index, as the stage's scale says. */
export interface StageDraft {
  readonly stage: string;
  readonly unit: 'db' | 'index';
  readonly value: number | null;
}

export type GainDraft =
  | { readonly mode: 'overall'; readonly db: number | null }
  | { readonly mode: 'stages'; readonly stages: readonly StageDraft[] }
  | { readonly mode: 'preset'; readonly name: string; readonly index: number | null };

export type DeviceSettingValue = boolean | number | string;

/** The last settings applied to the receiver, re-applied when it connects. */
export interface ReceiverDraft {
  readonly frequencyHz: number | null;
  readonly sampleRate: number | null;
  /** `null`: the driver's choice. */
  readonly bandwidthHz: number | null;
  readonly gain: GainDraft;
  /** The AGC mode, or `null` for off. */
  readonly agc: string | null;
  readonly format: string;
  /** A value the form could not read is `null` until it is fixed. */
  readonly deviceSettings: Readonly<Record<string, DeviceSettingValue | null>>;
}

export interface EntryDraft {
  readonly connectAtStartup: boolean;
  readonly reconnect: ReconnectDraft;
  /** `null`: the receiver opens with its own defaults. */
  readonly settings: ReceiverDraft | null;
  readonly biasTee: boolean;
  readonly recordAtStartup: boolean;
  /** Options of the entry this form does not edit, kept as they are. */
  readonly extra: Readonly<Record<string, unknown>>;
}

/** The entries of `sdr.devices` as the draft of the field holds them: the JSON the server stores. */
export type EntriesJson = Readonly<Record<string, unknown>>;

const KNOWN = ['connectAtStartup', 'reconnect', 'settings', 'biasTee', 'recordAtStartup'];

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function numberOrNull(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

function optionalNumber(value: unknown, fallback: number): number | null {
  return value === undefined ? fallback : numberOrNull(value);
}

function gainFrom(value: unknown): GainDraft {
  if (isRecord(value) && value['mode'] === 'stages' && Array.isArray(value['stages'])) {
    return {
      mode: 'stages',
      stages: value['stages'].filter(isRecord).map((stage) => {
        const index = numberOrNull(stage['index']);
        return index !== null && numberOrNull(stage['db']) === null
          ? { stage: String(stage['stage']), unit: 'index', value: index }
          : { stage: String(stage['stage']), unit: 'db', value: numberOrNull(stage['db']) };
      }),
    };
  }
  if (isRecord(value) && value['mode'] === 'preset') {
    return { mode: 'preset', name: String(value['name']), index: numberOrNull(value['index']) };
  }
  return { mode: 'overall', db: isRecord(value) ? numberOrNull(value['db']) : null };
}

function receiverFrom(value: unknown): ReceiverDraft | null {
  if (!isRecord(value)) return null;
  const settings = value['deviceSettings'];
  return {
    frequencyHz: numberOrNull(value['frequencyHz']),
    sampleRate: numberOrNull(value['sampleRate']),
    bandwidthHz: numberOrNull(value['bandwidthHz']),
    gain: gainFrom(value['gain']),
    agc: typeof value['agc'] === 'string' ? value['agc'] : null,
    format: typeof value['format'] === 'string' ? value['format'] : '',
    deviceSettings: isRecord(settings)
      ? (Object.fromEntries(
          Object.entries(settings).filter(
            ([, v]) => typeof v === 'boolean' || typeof v === 'number' || typeof v === 'string',
          ),
        ) as Record<string, DeviceSettingValue>)
      : {},
  };
}

/** The entry as the form edits it, read from the JSON of the document (missing options take their defaults). */
export function entryFromJson(value: unknown): EntryDraft {
  const source = isRecord(value) ? value : {};
  const reconnect = isRecord(source['reconnect']) ? source['reconnect'] : {};
  return {
    connectAtStartup: source['connectAtStartup'] === true,
    reconnect: {
      enabled: reconnect['enabled'] !== false,
      // Missing: the default. Present and unreadable (`null`): kept, so the form can say so.
      initialIntervalMs: optionalNumber(reconnect['initialIntervalMs'], DEFAULT_RECONNECT.initialIntervalMs),
      maxIntervalMs: optionalNumber(reconnect['maxIntervalMs'], DEFAULT_RECONNECT.maxIntervalMs),
    },
    settings: receiverFrom(source['settings']),
    biasTee: source['biasTee'] === true,
    recordAtStartup: source['recordAtStartup'] === true,
    extra: Object.fromEntries(Object.entries(source).filter(([key]) => !KNOWN.includes(key))),
  };
}

function gainJson(gain: GainDraft): Record<string, unknown> {
  switch (gain.mode) {
    case 'overall':
      return { mode: 'overall', db: gain.db };
    case 'preset':
      return { mode: 'preset', name: gain.name, index: gain.index };
    case 'stages':
      return {
        mode: 'stages',
        stages: gain.stages.map((stage) => ({ stage: stage.stage, [stage.unit]: stage.value })),
      };
  }
}

/** The JSON of an entry, in the shape of `docs/operations/configuration.md#sdr-device-entries`. */
export function entryToJson(entry: EntryDraft): Record<string, unknown> {
  const settings = entry.settings;
  return {
    ...entry.extra,
    connectAtStartup: entry.connectAtStartup,
    reconnect: {
      enabled: entry.reconnect.enabled,
      initialIntervalMs: entry.reconnect.initialIntervalMs,
      maxIntervalMs: entry.reconnect.maxIntervalMs,
    },
    settings:
      settings === null
        ? null
        : {
            frequencyHz: settings.frequencyHz,
            sampleRate: settings.sampleRate,
            bandwidthHz: settings.bandwidthHz,
            gain: gainJson(settings.gain),
            agc: settings.agc,
            format: settings.format,
            deviceSettings: settings.deviceSettings,
          },
    biasTee: entry.biasTee,
    recordAtStartup: entry.recordAtStartup,
  };
}

/** Whether every value an entry needs is there: a value the form could not read is `null`. */
export function entryIsComplete(entry: EntryDraft): boolean {
  const { reconnect, settings } = entry;
  if (reconnect.initialIntervalMs === null || reconnect.maxIntervalMs === null) return false;
  if (settings === null) return true;
  if (Object.values(settings.deviceSettings).some((value) => value === null)) return false;
  if (settings.frequencyHz === null || settings.sampleRate === null || settings.format === '') return false;
  switch (settings.gain.mode) {
    case 'overall':
      return settings.gain.db !== null;
    case 'preset':
      return settings.gain.index !== null;
    case 'stages':
      return settings.gain.stages.every((stage) => stage.value !== null);
  }
}

/** Whether the JSON of every entry of the field is complete. */
export function entriesAreComplete(entries: EntriesJson): boolean {
  return Object.values(entries).every((entry) => entryIsComplete(entryFromJson(entry)));
}

// ---- capabilities -----------------------------------------------------------------------------

/** Whether `value` is one of the values of the set. */
export function setAccepts(set: SdrValueSet, value: number): boolean {
  if (set.kind === 'list') return set.values.includes(value);
  return set.ranges.some((range) => {
    if (value < range.min || value > range.max) return false;
    if (range.step === null || range.step <= 0) return true;
    const steps = (value - range.min) / range.step;
    // A millionth of a step absorbs the rounding of decimal steps such as 0.1 dB.
    return Math.abs(steps - Math.round(steps)) < 1e-6;
  });
}

/** The lowest value of the set, or `null` for an empty one. */
export function setMinimum(set: SdrValueSet): number | null {
  const all = set.kind === 'list' ? set.values : set.ranges.map((range) => range.min);
  return all.length === 0 ? null : Math.min(...all);
}

/** The highest value of the set, or `null` for an empty one. */
export function setMaximum(set: SdrValueSet): number | null {
  const all = set.kind === 'list' ? set.values : set.ranges.map((range) => range.max);
  return all.length === 0 ? null : Math.max(...all);
}

/** The step of a set with one stepped range; `null` otherwise (a list, or ranges of any step). */
export function setStep(set: SdrValueSet): number | null {
  if (set.kind !== 'ranges' || set.ranges.length !== 1) return null;
  return set.ranges[0]?.step ?? null;
}

/** The value of the set nearest to `target`, or `null` for an empty set. */
export function nearestInSet(set: SdrValueSet, target: number): number | null {
  if (set.kind === 'list') {
    return set.values.reduce<number | null>(
      (best, value) => (best === null || Math.abs(value - target) < Math.abs(best - target) ? value : best),
      null,
    );
  }
  return set.ranges.reduce<number | null>((best, range) => {
    const clamped = Math.min(Math.max(target, range.min), range.max);
    const snapped =
      range.step !== null && range.step > 0
        ? Math.min(range.max, range.min + Math.round((clamped - range.min) / range.step) * range.step)
        : clamped;
    return best === null || Math.abs(snapped - target) < Math.abs(best - target) ? snapped : best;
  }, null);
}

/** The ways the gain of a receiver can be set, from its gain model. */
export type GainMode = GainDraft['mode'];

export function gainModes(gain: SdrGainModel): GainMode[] {
  const modes: GainMode[] = [];
  if (gain.stages.length > 0) modes.push('stages');
  if (gain.overall !== null) modes.push('overall');
  if (gain.presets.length > 0) modes.push('preset');
  return modes;
}

/** A gain of one mode at the lowest values the receiver accepts. */
export function defaultGain(gain: SdrGainModel, mode: GainMode): GainDraft {
  switch (mode) {
    case 'overall':
      return { mode, db: gain.overall === null ? null : setMinimum(gain.overall) };
    case 'preset':
      return { mode, name: gain.presets[0]?.name ?? '', index: 0 };
    case 'stages':
      return {
        mode,
        stages: gain.stages.map((stage) =>
          stage.scale.kind === 'decibels'
            ? { stage: stage.name, unit: 'db', value: setMinimum(stage.scale.values) }
            : { stage: stage.name, unit: 'index', value: 0 },
        ),
      };
  }
}

/** The default of a device-specific setting: the one its descriptor declares. */
export function settingValue(
  descriptor: SdrDeviceSetting,
  current: DeviceSettingValue | null | undefined,
): DeviceSettingValue | null {
  return current === undefined ? descriptor.default : current;
}

/**
 * The receiver settings a device starts from when the operator turns them on: the GOES HRIT
 * frequency and rate (or the nearest the receiver accepts), the first stream format the driver
 * lists (its preferred one), the first gain mode it offers at its lowest values, no AGC, the
 * bandwidth left to the driver.
 */
export function defaultReceiver(capabilities: SdrCapabilities): ReceiverDraft {
  const modes = gainModes(capabilities.gain);
  const mode = modes[0];
  return {
    frequencyHz: nearestInSet(capabilities.frequencies, DEFAULT_FREQUENCY_HZ),
    sampleRate: nearestInSet(capabilities.sampleRates, DEFAULT_SAMPLE_RATE),
    bandwidthHz: null,
    gain: mode === undefined ? { mode: 'overall', db: null } : defaultGain(capabilities.gain, mode),
    agc: null,
    format: capabilities.formats[0]?.format ?? '',
    deviceSettings: {},
  };
}
