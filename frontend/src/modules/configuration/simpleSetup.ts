// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  PluginMetadata,
  SatelliteProfileView,
  SdrCapabilities,
  SdrDevice,
  SdrDriverStatus,
  SdrGainModel,
  SdrValueSet,
} from '../../api/types';
import { DEFAULT_NAME_LENGTH, rowsFromJson, type InstanceRow } from './pipelineInstances';
import {
  defaultReceiver,
  entryFromJson,
  entryToJson,
  gainModes,
  nearestInSet,
  setAccepts,
  setMaximum,
  setMinimum,
  type EntriesJson,
  type GainDraft,
  type ReceiverDraft,
} from './sdrEntry';

/**
 * The derivation of the simple reception setup (ADR-023, task 234). The operator chooses a receiver,
 * a satellite and the products folder; this module turns the choice into the documents to save, or
 * into the reason the choice cannot work, with the numbers. No component state and no JSX. It
 * adds no rule of its own beyond the arithmetic of the choice: the server validates the documents.
 */

/** The gain a receiver starts from in the simple setup when it offers a preset: the value of the reference captures. */
const PRESET_START_INDEX = 15;
/** The preset the simple setup prefers when the receiver offers several. */
const PREFERRED_PRESET = 'sensitivity';

/** What a plugin says about a satellite, and the one it is chosen for. */
export interface SatelliteChoice {
  readonly view: SatelliteProfileView;
  /** The plugin that serves the satellite (the first available one in the station's order). */
  readonly plugin: PluginMetadata;
}

/**
 * The satellites some available plugin supports, in the order of the satellite list. A satellite no
 * plugin supports is left out (it cannot be received).
 */
export function satelliteChoices(
  profiles: readonly SatelliteProfileView[],
  plugins: readonly PluginMetadata[],
): SatelliteChoice[] {
  const choices: SatelliteChoice[] = [];
  for (const view of profiles) {
    const plugin = plugins.find((candidate) => candidate.supportedSatellites.includes(view.profile.id));
    if (plugin !== undefined) choices.push({ view, plugin });
  }
  return choices;
}

/** Whether the station can receive from this device now, and if not, why. */
export type ReceiverBlock =
  /** The driver of the receiver is not built into this station (`Unsupported`) or has no entry point (`Not Implemented`). */
  | { readonly kind: 'driver'; readonly state: 'Unsupported' | 'Not Implemented' }
  /** The receiver is listed but is not detected now. */
  | { readonly kind: 'notDetected' }
  /** The receiver failed or is owned by a reception. */
  | { readonly kind: 'error' }
  | { readonly kind: 'inUse'; readonly pipeline: string | null };

/** Why a detected device cannot be chosen; `null` when it can. */
export function receiverBlock(device: SdrDevice, drivers: readonly SdrDriverStatus[]): ReceiverBlock | null {
  const driver = drivers.find((candidate) => candidate.id === device.driver);
  if (driver !== undefined && (driver.state === 'Unsupported' || driver.state === 'Not Implemented')) {
    return { kind: 'driver', state: driver.state };
  }
  if (!device.detected) return { kind: 'notDetected' };
  if (device.availability.state === 'error') return { kind: 'error' };
  if (device.availability.state === 'owned') {
    return { kind: 'inUse', pipeline: device.availability.owner?.pipeline ?? null };
  }
  return null;
}

/** The drivers the station cannot use (not built in), for the list of what is missing. */
export function unsupportedDrivers(drivers: readonly SdrDriverStatus[]): SdrDriverStatus[] {
  return drivers.filter((driver) => driver.state === 'Unsupported');
}

// ---- values -----------------------------------------------------------------------------------

/** The step of a range value: the value `at` rounded up to the next one of the range grid. */
function snapUp(value: number, minimum: number, step: number | null): number {
  if (step === null || step <= 0) return value;
  const steps = Math.ceil((value - minimum) / step - 1e-9);
  return minimum + steps * step;
}

/** The lowest value of the set that is at or above `target`; `null` when none is. */
export function lowestAtOrAbove(set: SdrValueSet, target: number): number | null {
  let best: number | null = null;
  const consider = (value: number) => {
    if (value >= target && (best === null || value < best)) best = value;
  };
  if (set.kind === 'list') {
    set.values.forEach(consider);
    return best;
  }
  for (const range of set.ranges) {
    if (range.max < target) continue;
    const start = Math.max(range.min, target);
    const value = snapUp(start, range.min, range.step);
    if (value <= range.max) consider(value);
  }
  return best;
}

/** The value of the set nearest to the middle of its extent: the starting level of a gain stage. */
function middleOf(set: SdrValueSet): number | null {
  const low = setMinimum(set);
  const high = setMaximum(set);
  return low === null || high === null ? null : nearestInSet(set, (low + high) / 2);
}

/**
 * The gain a receiver starts from: the middle of its range, never the lowest value (a receiver at
 * its lowest gain hears nothing) and never the highest (it overloads). One overall value when the
 * receiver has one, else a preset (the `sensitivity` one at the level of the reference captures),
 * else each stage at the middle of its scale. The operator tunes it afterwards.
 */
export function startingGain(gain: SdrGainModel): GainDraft {
  const modes = gainModes(gain);
  if (gain.overall !== null) return { mode: 'overall', db: middleOf(gain.overall) };
  const preset = gain.presets.find((candidate) => candidate.name === PREFERRED_PRESET) ?? gain.presets[0];
  if (preset !== undefined) {
    return { mode: 'preset', name: preset.name, index: Math.min(PRESET_START_INDEX, preset.maxIndex) };
  }
  if (modes.includes('stages')) {
    return {
      mode: 'stages',
      stages: gain.stages.map((stage) =>
        stage.scale.kind === 'decibels'
          ? { stage: stage.name, unit: 'db' as const, value: middleOf(stage.scale.values) }
          : { stage: stage.name, unit: 'index' as const, value: Math.round(stage.scale.max / 2) },
      ),
    };
  }
  // A receiver with no gain control: the entry says so and the server has the last word.
  return { mode: 'overall', db: null };
}

// ---- names ------------------------------------------------------------------------------------

/** A lowercase identifier made of the letters and digits of `text`, separated by single hyphens. */
function slug(text: string): string {
  return text
    .toLowerCase()
    .replace(/[^a-z0-9]+/g, '-')
    .replace(/^-+|-+$/g, '');
}

/**
 * The name of the reception: `<satellite>-<driver>`, then `-2`, `-3`… when taken. Always a valid
 * identifier (lowercase letters, digits and hyphens, starting with a letter or a digit) of at most
 * `maxLength` characters; the base is shortened, never the suffix.
 */
export function generateName(
  satellite: string,
  driver: string,
  taken: readonly string[],
  maxLength: number = DEFAULT_NAME_LENGTH,
): string {
  const used = new Set(taken);
  const base = slug(`${satellite}-${driver}`) || 'reception';
  for (let n = 1; n < 10_000; n += 1) {
    const suffix = n === 1 ? '' : `-${String(n)}`;
    const head = base.slice(0, Math.max(1, maxLength - suffix.length)).replace(/-+$/g, '');
    const name = `${head}${suffix}`;
    if (!used.has(name)) return name;
  }
  return base;
}

// ---- derivation -------------------------------------------------------------------------------

/** What the operator chose and what the station knows. */
export interface SetupInput {
  readonly device: SdrDevice;
  /** The capabilities of the device; `null` while unknown. */
  readonly capabilities: SdrCapabilities | null;
  /** The entries of `sdr.devices` in the document now. */
  readonly entries: EntriesJson;
  readonly satellite: SatelliteChoice;
  /** The pipeline of the plugin the reception uses: the first one it declares. */
  readonly pipeline: string;
  /** The names of the receptions that exist (`pipelines.instances`). */
  readonly instanceNames: readonly string[];
  /** The longest name the server accepts. */
  readonly nameMaxLength: number;
  /** The Bias-T choice of the operator; never on unless chosen. */
  readonly biasTee: boolean;
}

/** Why the choice cannot work, with the numbers the operator needs. */
export type Refusal =
  | { readonly kind: 'capabilitiesUnknown' }
  | { readonly kind: 'noPipeline' }
  | { readonly kind: 'noTransmission'; readonly protocol: string }
  | { readonly kind: 'sampleRate'; readonly required: number; readonly highest: number | null }
  | { readonly kind: 'bandwidth'; readonly required: number; readonly highest: number }
  | { readonly kind: 'frequency'; readonly frequencyHz: number; readonly lowest: number | null; readonly highest: number | null }
  | { readonly kind: 'configuredSampleRate'; readonly required: number; readonly configured: number }
  | { readonly kind: 'configuredBandwidth'; readonly required: number; readonly configured: number };

/** The derived reception: the documents to save and what the summary shows. */
export interface Derived {
  readonly name: string;
  readonly plugin: string;
  readonly pipeline: string;
  readonly satellite: string;
  readonly deviceId: string;
  /** The receiver has no entry yet, or an entry without receiver settings: it is written. */
  readonly receiverWritten: 'added' | 'completed' | 'unchanged';
  /** The sample rate and gain in effect for the receiver (the stored ones, or the derived ones). */
  readonly sampleRate: number | null;
  readonly gain: GainDraft | null;
  readonly frequencyHz: number | null;
  readonly biasTee: boolean;
  /** The whole `sdr.devices` to save, or `null` when nothing changes there. */
  readonly devices: EntriesJson | null;
  /** The instance, as `pipelines.instances.<name>` stores it. */
  readonly instance: Record<string, unknown>;
}

export type Derivation =
  | { readonly ok: true; readonly value: Derived }
  | { readonly ok: false; readonly refusal: Refusal };

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

const refuse = (refusal: Refusal): Derivation => ({ ok: false, refusal });

/** The frequency in effect of the transmission the plugin decodes in the profile; `null` when it declares none. */
export function transmissionFrequency(view: SatelliteProfileView, protocol: string): number | null {
  const transmission = view.profile.transmissions.find((candidate) => candidate.plugin === protocol);
  if (transmission === undefined) return null;
  const effective = view.effectiveTransmissions.find((candidate) => candidate.id === transmission.id);
  return effective?.frequencyHz ?? transmission.frequencyHz.value;
}

/** The sample rate and bandwidth already stored in an entry's receiver settings. */
function storedSettings(entry: unknown): { rate: number | null; bandwidth: number | null } | null {
  if (!isRecord(entry) || !isRecord(entry['settings'])) return null;
  const rate = entry['settings']['sampleRate'];
  const bandwidth = entry['settings']['bandwidthHz'];
  return {
    rate: typeof rate === 'number' ? rate : null,
    bandwidth: typeof bandwidth === 'number' ? bandwidth : null,
  };
}

/**
 * The documents a choice stands for, or why it cannot work. The pipeline's hardware requirements
 * (`minSampleRate`, `minBandwidthHz`) decide: a receiver that cannot meet them is refused here
 * with the numbers, as the station would refuse the start. An entry that already has receiver
 * settings is used as it is, never overwritten; its stored numbers are checked the same way.
 */
export function derive(input: SetupInput): Derivation {
  const { device, capabilities, entries, satellite, pipeline } = input;
  const { plugin } = satellite;
  const requirements = plugin.hardwareRequirements;
  if (pipeline === '') return refuse({ kind: 'noPipeline' });
  const frequency = transmissionFrequency(satellite.view, plugin.protocol);
  if (frequency === null) return refuse({ kind: 'noTransmission', protocol: plugin.protocol });

  const existing: unknown = Object.hasOwn(entries, device.id) ? entries[device.id] : undefined;
  const stored = storedSettings(existing);
  const biasTee = input.biasTee;
  let devices: EntriesJson | null = null;
  let receiverWritten: Derived['receiverWritten'] = 'unchanged';
  let sampleRate: number | null;
  let gain: GainDraft | null;
  let frequencyHz: number | null;

  if (stored !== null) {
    // The receiver is configured: its settings are the operator's and stay as they are.
    if (stored.rate !== null && stored.rate < requirements.minSampleRate) {
      return refuse({ kind: 'configuredSampleRate', required: requirements.minSampleRate, configured: stored.rate });
    }
    if (stored.bandwidth !== null && stored.bandwidth < requirements.minBandwidthHz) {
      return refuse({ kind: 'configuredBandwidth', required: requirements.minBandwidthHz, configured: stored.bandwidth });
    }
    const entry = entryFromJson(existing);
    sampleRate = entry.settings?.sampleRate ?? null;
    gain = entry.settings?.gain ?? null;
    frequencyHz = entry.settings?.frequencyHz ?? null;
    if (entry.biasTee !== biasTee) {
      devices = { ...entries, [device.id]: entryToJson({ ...entry, biasTee }) };
    }
  } else {
    if (capabilities === null) return refuse({ kind: 'capabilitiesUnknown' });
    const rate = lowestAtOrAbove(capabilities.sampleRates, requirements.minSampleRate);
    if (rate === null) {
      return refuse({
        kind: 'sampleRate',
        required: requirements.minSampleRate,
        highest: setMaximum(capabilities.sampleRates),
      });
    }
    if (capabilities.bandwidths !== null) {
      const widest = setMaximum(capabilities.bandwidths);
      if (widest !== null && widest < requirements.minBandwidthHz) {
        return refuse({ kind: 'bandwidth', required: requirements.minBandwidthHz, highest: widest });
      }
    }
    if (!setAccepts(capabilities.frequencies, frequency)) {
      return refuse({
        kind: 'frequency',
        frequencyHz: frequency,
        lowest: setMinimum(capabilities.frequencies),
        highest: setMaximum(capabilities.frequencies),
      });
    }
    const base = defaultReceiver(capabilities);
    const settings: ReceiverDraft = { ...base, frequencyHz: frequency, sampleRate: rate, gain: startingGain(capabilities.gain) };
    const entry = entryFromJson(existing);
    const written = existing === undefined ? { ...entry, connectAtStartup: true } : entry;
    devices = { ...entries, [device.id]: entryToJson({ ...written, settings, biasTee }) };
    receiverWritten = existing === undefined ? 'added' : 'completed';
    sampleRate = rate;
    gain = settings.gain;
    frequencyHz = frequency;
  }

  const name = generateName(satellite.view.profile.id, device.driver, input.instanceNames, input.nameMaxLength);
  return {
    ok: true,
    value: {
      name,
      plugin: plugin.id,
      pipeline,
      satellite: satellite.view.profile.id,
      deviceId: device.id,
      receiverWritten,
      sampleRate,
      gain,
      frequencyHz,
      biasTee,
      devices,
      instance: {
        plugin: plugin.id,
        pipeline,
        source: { device: device.id },
        satellite: satellite.view.profile.id,
        parameters: {},
        autostart: true,
      },
    },
  };
}

// ---- existing receptions ----------------------------------------------------------------------

/** Whether a reception uses a non-default parameter or a playback file: the simple setup does not edit it. */
export function isAdvancedOnly(row: InstanceRow): boolean {
  if (row.source === null || row.source.kind === 'file') return true;
  return Object.values(row.parameters).some((values) => Object.keys(values).length > 0);
}

/** The receptions of the document, with whether each is edited only in the advanced mode. */
export function receptionsOf(instances: unknown): { readonly row: InstanceRow; readonly advancedOnly: boolean }[] {
  return rowsFromJson(instances).map((row) => ({ row, advancedOnly: isAdvancedOnly(row) }));
}
