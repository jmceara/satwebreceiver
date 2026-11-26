// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  PipelineList,
  PluginDetail,
  PluginMetadata,
  PluginParameter,
  PluginPipeline,
  PluginSummary,
  SatelliteList,
  SdrDeviceList,
} from '../api/types';

/**
 * A GOES HRIT-like plugin, its receivers, satellites and two stored receptions (task 207; shared by
 * the model tests of `pipelines.instances` and the reception tests of the Pipeline Manager, task 330).
 */

export const DEVICE_ID = 'airspy:sn:A74068C82F6B6D5F';

const param = (partial: Partial<PluginParameter> & Pick<PluginParameter, 'key' | 'kind' | 'default'>): PluginParameter => ({
  unit: null,
  descriptionKey: `stage.test.${partial.key}`,
  live: false,
  ...partial,
});

/** A GOES HRIT-like pipeline: a demodulator with parameters of every kind, and a stage with none. */
export const GOES_PIPELINE: PluginPipeline = {
  id: 'goes-hrit-reception',
  name: 'GOES HRIT reception',
  version: '1.0.0',
  contractVersion: 1,
  links: [],
  stages: [
    {
      id: 'demod',
      kind: 'goes.demod',
      inputs: [],
      outputs: [],
      parameters: [
        param({ key: 'symbol_rate', unit: 'Bd', kind: { type: 'float', min: 1000, max: 2_000_000 }, default: 927_000 }),
        param({ key: 'agc', kind: { type: 'boolean' }, default: true, live: true }),
        param({ key: 'mode', kind: { type: 'enumeration', choices: ['fast', 'slow'] }, default: 'fast' }),
      ],
    },
    { id: 'decode', kind: 'goes.decode', inputs: [], outputs: [], parameters: [] },
  ],
};

/** A pipeline of a kind the application has no stage factory for: its parameters are not known. */
export const OTHER_PIPELINE: PluginPipeline = {
  id: 'other-chain',
  name: 'Other chain',
  version: '1.0.0',
  contractVersion: 1,
  links: [],
  stages: [{ id: 'mystery', kind: 'other.mystery', inputs: [], outputs: [], parameters: null }],
};

function summary(position: number, id: string, name: string, state: PluginSummary['state'] = 'available'): PluginSummary {
  return { position, id, name, protocol: id, version: '0.1.0', state, reasons: [] };
}

function detail(id: string, name: string, pipeline: PluginPipeline, satellites: string[]): PluginDetail {
  const metadata: PluginMetadata = {
    id,
    name,
    version: '0.1.0',
    description: 'A test plugin.',
    protocol: id,
    supportedSatellites: satellites,
    capabilities: [],
    hardwareRequirements: { minSampleRate: 1, minBandwidthHz: 1, platforms: [] },
    configurationParameters: [],
    availablePipelines: [pipeline],
    outputFormats: [],
    dependencies: [],
    compatibility: { pluginContract: '1.0', pipelineContract: 1, stageContract: '1.0', validatedPlatforms: [] },
  };
  return { ...summary(0, id, name), metadata };
}

export const PLUGINS = [summary(0, 'goes-hrit', 'GOES HRIT'), summary(1, 'other', 'Other plugin'), summary(2, 'broken', 'Broken plugin', 'error')];
export const DETAILS: Record<string, PluginDetail> = {
  'goes-hrit': detail('goes-hrit', 'GOES HRIT', GOES_PIPELINE, ['goes-16', 'goes-18']),
  other: detail('other', 'Other plugin', OTHER_PIPELINE, ['noaa-19']),
};

const profile = (id: string, name: string) => ({ profile: { id, name }, effectiveTransmissions: [], suggested: false, selectedBy: [] });
export const SATELLITES = {
  revision: '1',
  profiles: [profile('goes-16', 'GOES-16'), profile('goes-18', 'GOES-18'), profile('noaa-19', 'NOAA 19')],
  skipped: [],
  ignoredOverrides: [],
  selections: [],
  suggestion: null,
} as unknown as SatelliteList;

export const device = (id: string, model: string, configured: boolean, state: string) => ({
  id,
  driver: id.split(':')[0],
  model,
  configured,
  detected: true,
  availability: { state, lifecycle: null, standardState: null, reason: null, owner: null },
});
export const DEVICES = {
  revision: 1,
  lastScan: null,
  scanIntervalSeconds: 5,
  devices: [device(DEVICE_ID, 'Airspy Mini', true, 'free'), device('rtlsdr:sn:00000001', 'RTL-SDR', false, 'free')],
  drivers: [],
} as unknown as SdrDeviceList;

export const SINCE = '2026-11-14T10:00:00.000Z';
export const running = (name: string, state: string): PipelineList['instances'][number] =>
  ({
    name,
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: DEVICE_ID,
    satellite: null,
    autostart: false,
    state: { name: state, reason: null, since: SINCE },
    lastError: null,
  }) as PipelineList['instances'][number];

export const STORED = {
  main: {
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: { device: DEVICE_ID },
    satellite: 'goes-18',
    parameters: { demod: { symbol_rate: 1_000_000.0 } },
    autostart: true,
  },
  replay: {
    plugin: 'goes-hrit',
    pipeline: 'goes-hrit-reception',
    source: { file: 'goes.raw' },
    satellite: null,
    parameters: {},
    autostart: false,
  },
};
