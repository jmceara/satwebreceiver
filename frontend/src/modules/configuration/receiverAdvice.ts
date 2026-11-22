// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * What the receiver dialog recommends (task 296): the needs of the receptions that use a receiver,
 * the smallest accepted sample rate that meets them, and the network use of each sample format.
 * Pure: every number comes from the plugins' declared requirements (`hardwareRequirements`), the
 * pipeline instances of the document and the receiver's capabilities; nothing is invented here.
 */

import type { PluginMetadata, SdrValueSet } from '../../api/types';
import { lowestAtOrAbove } from './simpleSetup';

/** What the receptions that use one receiver need. */
export interface ReceiverNeeds {
  /** The names of the pipeline instances that use the receiver, in document order. */
  readonly receptions: readonly string[];
  /** The largest `minSampleRate` of their plugins, in samples per second; `null` when none declares one. */
  readonly minSampleRate: number | null;
  /** The largest `minBandwidthHz` of their plugins; `null` when none declares one. */
  readonly minBandwidthHz: number | null;
  /** The plugins named by a reception whose requirements are not known (not loaded, or not available). */
  readonly unknownPlugins: readonly string[];
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/**
 * The needs of the receptions that take their samples from `deviceId`, from the `pipelines.instances`
 * object of the document and the metadata of the plugins that can run.
 */
export function receiverNeeds(instances: unknown, deviceId: string, plugins: readonly PluginMetadata[]): ReceiverNeeds {
  const receptions: string[] = [];
  const unknown = new Set<string>();
  let minSampleRate: number | null = null;
  let minBandwidthHz: number | null = null;
  if (isRecord(instances)) {
    for (const [name, instance] of Object.entries(instances)) {
      if (!isRecord(instance)) continue;
      const source = instance['source'];
      if (!isRecord(source) || source['device'] !== deviceId) continue;
      receptions.push(name);
      const pluginId = typeof instance['plugin'] === 'string' ? instance['plugin'] : '';
      const plugin = plugins.find((candidate) => candidate.id === pluginId);
      if (plugin === undefined) {
        if (pluginId !== '') unknown.add(pluginId);
        continue;
      }
      const { minSampleRate: rate, minBandwidthHz: width } = plugin.hardwareRequirements;
      if (rate > 0) minSampleRate = Math.max(minSampleRate ?? 0, rate);
      if (width > 0) minBandwidthHz = Math.max(minBandwidthHz ?? 0, width);
    }
  }
  return { receptions, minSampleRate, minBandwidthHz, unknownPlugins: [...unknown] };
}

/** The sample rate to suggest: the smallest the receiver accepts at or above the need; `null` when none meets it or nothing is needed. */
export function suggestedRate(rates: SdrValueSet, minimum: number | null): number | null {
  return minimum === null ? null : lowestAtOrAbove(rates, minimum);
}

/** The bytes one complex sample (I and Q) takes in a format: `cu8` 2, `cs16` 4, `cf32` 8; `null` for a format not known. */
export function bytesPerSample(format: string): number | null {
  switch (format) {
    case 'cu8':
    case 'cs8':
      return 2;
    case 'cs16':
      return 4;
    case 'cf32':
      return 8;
    default:
      return null;
  }
}

/** The data a stream of `rate` samples per second in `format` carries, in bits per second; `null` for an unknown format. */
export function streamBitsPerSecond(rate: number, format: string): number | null {
  const bytes = bytesPerSample(format);
  return bytes === null ? null : rate * bytes * 8;
}
