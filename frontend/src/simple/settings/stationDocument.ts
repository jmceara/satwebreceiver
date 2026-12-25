// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from '../../api/client';
import type { ConfigDocument, SdrCapabilities, SdrDevice } from '../../api/types';
import { DEFAULT_NAME_LENGTH } from '../../modules/configuration/pipelineInstances';
import { entryFromJson, entryToJson, type EntriesJson } from '../../modules/configuration/sdrEntry';
import { DEFAULT_PIPELINE_ID } from '../../modules/satellite-manager/SatelliteManagerPage';
import { derive, type SatelliteChoice } from '../../modules/configuration/simpleSetup';

/** The parts of the configuration of the station the Settings of the Simple mode read and write. No JSX. */

type Json = Record<string, unknown>;

const isRecord = (value: unknown): value is Json => typeof value === 'object' && value !== null && !Array.isArray(value);

export function sectionOf(document: ConfigDocument, name: string): Json {
  const section = document.settings[name];
  return isRecord(section) ? section : {};
}

const recordOf = (section: Json, key: string): Json => {
  const value = section[key];
  return isRecord(value) ? value : {};
};

export interface Place {
  readonly latitude: number;
  readonly longitude: number;
}

/** The registered place of the station; `null` until both coordinates are there. */
export function placeOf(document: ConfigDocument): Place | null {
  const { latitude, longitude } = recordOf(sectionOf(document, 'antenna'), 'station');
  return typeof latitude === 'number' && typeof longitude === 'number' ? { latitude, longitude } : null;
}

export const deviceEntries = (document: ConfigDocument): EntriesJson => recordOf(sectionOf(document, 'sdr'), 'devices');
export const receptionEntries = (document: ConfigDocument): Json => recordOf(sectionOf(document, 'pipelines'), 'instances');

/** Whether the power through the cable is switched on for a receiver, as the station keeps it. */
export function biasTeeOf(document: ConfigDocument, device: string): boolean {
  const entries = deviceEntries(document);
  return Object.hasOwn(entries, device) && entryFromJson(entries[device]).biasTee;
}

/** The satellite chosen before there is a receiver (`satellites.selection`, as the satellite screen keeps it). */
export function rememberedSatellite(document: ConfigDocument): string | null {
  const id = recordOf(sectionOf(document, 'satellites'), 'selection')[DEFAULT_PIPELINE_ID];
  return typeof id === 'string' ? id : null;
}

type SaveApi = Pick<ApiClient, 'saveConfigSection'>;
type ReceiverApi = Pick<ApiClient, 'saveConfigSection' | 'getSdrCapabilities' | 'probeSdrDevice'>;

/** Saves sections one after the other, each on the revision the one before returned. */
export async function saveSections(
  api: SaveApi,
  document: ConfigDocument,
  sections: readonly (readonly [name: string, values: Json])[],
): Promise<void> {
  let { revision } = document;
  for (const [name, values] of sections) {
    revision = (await api.saveConfigSection(name, values, revision)).revision;
  }
}

/** Saves the place, keeping the other facts of the station (name, notes, time zone). */
export function savePlace(api: SaveApi, document: ConfigDocument, place: Place & { readonly altitude: number | null }): Promise<void> {
  const antenna = sectionOf(document, 'antenna');
  const station: Json = { ...recordOf(antenna, 'station'), latitude: place.latitude, longitude: place.longitude };
  // The height a browser reports is above the ellipsoid.
  if (place.altitude !== null) Object.assign(station, { altitudeM: Math.round(place.altitude), altitudeReference: 'ellipsoid' });
  return saveSections(api, document, [['antenna', { ...antenna, station }]]);
}

/** Keeps the power through the cable for a receiver that is not open: the station applies it when it connects. */
export function saveBiasTee(api: SaveApi, document: ConfigDocument, device: string, on: boolean): Promise<void> {
  const sdr = sectionOf(document, 'sdr');
  const entries = deviceEntries(document);
  const entry = entryFromJson(Object.hasOwn(entries, device) ? entries[device] : undefined);
  return saveSections(api, document, [['sdr', { ...sdr, devices: { ...entries, [device]: entryToJson({ ...entry, biasTee: on }) } }]]);
}

/** The reception with another satellite; everything else of it stays. */
export function saveSatellite(api: SaveApi, document: ConfigDocument, reception: string, choice: SatelliteChoice): Promise<void> {
  const pipelines = sectionOf(document, 'pipelines');
  const instances = receptionEntries(document);
  const stored = recordOf(instances, reception);
  return saveSections(api, document, [
    ['pipelines', { ...pipelines, instances: { ...instances, [reception]: { ...stored, satellite: choice.view.profile.id } } }],
  ]);
}

export type ReceiverRefusal = 'cannotReceive' | 'noAnswer';

/**
 * Uses a receiver for the satellite: the settings it needs come from the same derivation as the reception setup
 * (`simpleSetup.ts`). With a reception, its receiver changes and the rest of it stays; without one, it is created and starts by
 * itself. Returns why the receiver cannot be used, or `null` once saved.
 */
async function saveReceiver(
  api: SaveApi,
  document: ConfigDocument,
  {
    device,
    capabilities,
    choice,
    reception,
    biasTee,
  }: {
    readonly device: SdrDevice;
    readonly capabilities: SdrCapabilities | null;
    readonly choice: SatelliteChoice;
    readonly reception: string | null;
    readonly biasTee: boolean;
  },
): Promise<ReceiverRefusal | null> {
  const instances = receptionEntries(document);
  const derivation = derive({
    device,
    capabilities,
    entries: deviceEntries(document),
    satellite: choice,
    pipeline: choice.plugin.availablePipelines[0]?.id ?? '',
    instanceNames: Object.keys(instances),
    nameMaxLength: DEFAULT_NAME_LENGTH,
    biasTee,
  });
  if (!derivation.ok) return derivation.refusal.kind === 'capabilitiesUnknown' ? 'noAnswer' : 'cannotReceive';
  const { value } = derivation;
  const next =
    reception === null
      ? { [value.name]: value.instance }
      : { [reception]: { ...recordOf(instances, reception), source: { device: device.id } } };
  await saveSections(api, document, [
    ...(value.devices === null ? [] : [['sdr', { ...sectionOf(document, 'sdr'), devices: value.devices }] as const]),
    ['pipelines', { ...sectionOf(document, 'pipelines'), instances: { ...instances, ...next } }],
    // The first reception of a station made in the Simple mode: without the colour pictures it would never show one.
    ...(reception === null && sectionOf(document, 'images')['enhancedProducts'] !== true
      ? [['images', { ...sectionOf(document, 'images'), enhancedProducts: true }] as const]
      : []),
  ]);
  return null;
}

/** Asks the receiver what it can do, when nobody did yet, and uses it for the satellite. */
export async function applyReceiver(
  api: ReceiverApi,
  document: ConfigDocument,
  use: { readonly device: SdrDevice; readonly choice: SatelliteChoice; readonly reception: string | null; readonly biasTee: boolean },
): Promise<ReceiverRefusal | null> {
  let answer = await api.getSdrCapabilities(use.device.id);
  if (answer.source === 'unknown') {
    try {
      answer = await api.probeSdrDevice(use.device.id);
    } catch {
      return 'noAnswer';
    }
  }
  return saveReceiver(api, document, { ...use, capabilities: answer.capabilities });
}
