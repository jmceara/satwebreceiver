// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  PluginMetadata,
  SatelliteProfileView,
  SdrCapabilities,
  SdrDevice,
  SdrDriverStatus,
} from '../api/types';

/**
 * Fixtures of the simple reception setup tests (task 234): an RTL-SDR and an Airspy as their
 * drivers describe them (`docs/hardware/rtl-sdr.md`, `docs/hardware/airspy.md`), and a plugin and
 * satellites shaped like GOES HRIT. Values the tests assert come from here.
 */

export const RTL_ID = 'rtlsdr:sn:00000001';
export const AIRSPY_ID = 'airspy:sn:A74068C82F6B6D5F';

const free = {
  state: 'free',
  lifecycle: 'detected',
  standardState: 'Available',
  reason: null,
  owner: null,
} as const;

export function device(id: string, driver: string, model: string, extra: Partial<SdrDevice> = {}): SdrDevice {
  return {
    id,
    driver,
    manufacturer: 'Test',
    model,
    serial: '****0001',
    firmware: null,
    simulated: false,
    stableIdentifier: true,
    detected: true,
    configured: false,
    availability: free,
    capabilities: 'unknown',
    ...extra,
  };
}

export const RTL_DEVICE = device(RTL_ID, 'rtlsdr', 'RTL-SDR Blog V3');
export const AIRSPY_DEVICE = device(AIRSPY_ID, 'airspy', 'Airspy Mini');

export const DRIVERS: SdrDriverStatus[] = [
  { id: 'rtlsdr', state: 'Available', reason: null, devices: 1, scanPostponed: false },
  { id: 'airspy', state: 'Available', reason: null, devices: 1, scanPostponed: false },
  { id: 'soapysdr', state: 'Unsupported', reason: null, devices: 0, scanPostponed: false },
];

const bias = (supported: boolean): SdrCapabilities['biasTee'] => ({
  supported,
  readback: false,
  voltageMv: null,
  maxCurrentMa: null,
  limitations: [],
});

/** The RTL-SDR Blog V3: the library's rate ranges, one overall gain from a table, a 6 MHz bandwidth. */
export const RTL_CAPABILITIES: SdrCapabilities = {
  revision: 1,
  frequencies: { kind: 'ranges', ranges: [{ min: 500_000, max: 1_766_000_000, step: null }] },
  sampleRates: {
    kind: 'ranges',
    ranges: [
      { min: 225_001, max: 300_000, step: null },
      { min: 900_001, max: 3_200_000, step: null },
    ],
  },
  bandwidths: { kind: 'list', values: [6_000_000] },
  gain: {
    stages: [],
    overall: { kind: 'list', values: [0, 0.9, 1.4, 12.5, 14.4, 15.7, 16.6, 19.7, 20.7, 22.9, 25.4, 28, 29.7, 33.8, 36.4, 37.2, 38.6, 40.2, 42.1, 43.4, 43.9, 44.5, 48, 49.6] },
    presets: [],
  },
  agcModes: [],
  biasTee: bias(true),
  temperatureSensor: false,
  formats: [{ format: 'cu8', resolutionBits: 8 }],
  streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: true, agc: true, biasTee: true },
  deviceSettings: [],
};

/** The Airspy Mini: three rates, three index stages, two presets, no overall gain and no bandwidth. */
export const AIRSPY_CAPABILITIES: SdrCapabilities = {
  revision: 1,
  frequencies: { kind: 'ranges', ranges: [{ min: 24_000_000, max: 1_750_000_000, step: null }] },
  sampleRates: { kind: 'list', values: [3_000_000, 6_000_000] },
  bandwidths: null,
  gain: {
    stages: [
      { name: 'lna', scale: { kind: 'index', max: 14 } },
      { name: 'mixer', scale: { kind: 'index', max: 15 } },
      { name: 'vga', scale: { kind: 'index', max: 15 } },
    ],
    overall: null,
    presets: [
      { name: 'linearity', maxIndex: 21 },
      { name: 'sensitivity', maxIndex: 21 },
    ],
  },
  agcModes: ['lna', 'mixer', 'lna_mixer'],
  biasTee: bias(true),
  temperatureSensor: false,
  formats: [
    { format: 'cs16', resolutionBits: 12 },
    { format: 'cf32', resolutionBits: 12 },
  ],
  streamingChanges: { frequency: true, sampleRate: false, bandwidth: false, gain: true, agc: true, biasTee: true },
  deviceSettings: [],
};

/** A receiver too slow for GOES HRIT, with no Bias-T: 1.8 MS/s is the most it reaches. */
export const SLOW_CAPABILITIES: SdrCapabilities = {
  ...RTL_CAPABILITIES,
  sampleRates: { kind: 'list', values: [1_024_000, 1_800_000] },
  biasTee: bias(false),
};

export const GOES_PLUGIN: PluginMetadata = {
  id: 'goes-hrit',
  name: 'GOES-R HRIT',
  version: '0.1.0',
  description: 'GOES-R HRIT and EMWIN reception',
  protocol: 'goes-hrit',
  supportedSatellites: ['goes-16', 'goes-18', 'goes-19'],
  capabilities: [],
  hardwareRequirements: { minSampleRate: 1_854_000, minBandwidthHz: 1_200_000, platforms: [] },
  configurationParameters: [],
  availablePipelines: [
    { id: 'goes-hrit-reception', name: 'GOES HRIT reception', version: '1.0.0', contractVersion: 1, stages: [], links: [] },
    { id: 'goes-hrit-other', name: 'Another chain', version: '1.0.0', contractVersion: 1, stages: [], links: [] },
  ],
  outputFormats: [],
  dependencies: [],
  compatibility: { pluginContract: '1.0', pipelineContract: 1, stageContract: '1.0', validatedPlatforms: [] },
};

export function satellite(id: string, name: string, status: SatelliteProfileView['profile']['status']['value'], frequencyHz = 1_694_100_000): SatelliteProfileView {
  return {
    profile: {
      schemaVersion: 1,
      id,
      name,
      operator: 'Test operator',
      profileVersion: 1,
      synthetic: false,
      orbit: { type: 'geostationary', longitudeDegrees: { value: -75.2, source: 'test', verifiedOn: '2026-11-01' } },
      status: { value: status, source: 'test', verifiedOn: '2026-11-01' },
      transmissions: [
        {
          id: 'hrit',
          plugin: 'goes-hrit',
          frequencyHz: { value: frequencyHz, source: 'test', verifiedOn: '2026-11-01' },
          polarization: 'linear',
          symbolRateReference: null,
        },
      ],
    },
    effectiveTransmissions: [{ id: 'hrit', frequencyHz, profileFrequencyHz: frequencyHz, overridden: false }],
    suggested: false,
    selectedBy: [],
  };
}

export const GOES_19 = satellite('goes-19', 'GOES-19', 'transmitting');
export const GOES_18 = satellite('goes-18', 'GOES-18', 'not-transmitting');
/** A profile no plugin supports: it is not offered. */
export const OTHER_SATELLITE = satellite('other-1', 'Other satellite', 'transmitting', 137_100_000);
