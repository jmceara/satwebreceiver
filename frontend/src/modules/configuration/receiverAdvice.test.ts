// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { PluginMetadata } from '../../api/types';
import { bytesPerSample, receiverNeeds, streamBitsPerSecond, suggestedRate } from './receiverAdvice';

const plugin = (id: string, minSampleRate: number, minBandwidthHz: number): PluginMetadata =>
  ({ id, hardwareRequirements: { minSampleRate, minBandwidthHz, platforms: [] } }) as unknown as PluginMetadata;

const RTL = 'rtlsdr:sn:00000020';

describe('the needs of the receptions of a receiver', () => {
  it('take the largest requirement of the plugins of the receptions that use the receiver, and only those', () => {
    const instances = {
      'goes-19': { plugin: 'goes-hrit', source: { device: RTL } },
      'goes-18': { plugin: 'wide', source: { device: RTL } },
      other: { plugin: 'huge', source: { device: 'airspy:sn:1' } },
      replay: { plugin: 'huge', source: { file: 'noaa19' } },
    };
    const needs = receiverNeeds(instances, RTL, [plugin('goes-hrit', 2_000_000, 1_200_000), plugin('wide', 2_400_000, 0), plugin('huge', 10_000_000, 5_000_000)]);
    expect(needs).toEqual({ receptions: ['goes-19', 'goes-18'], minSampleRate: 2_400_000, minBandwidthHz: 1_200_000, unknownPlugins: [] });
  });

  it('say so when no reception uses the receiver, and name a plugin whose requirements are not known', () => {
    expect(receiverNeeds(undefined, RTL, [])).toEqual({ receptions: [], minSampleRate: null, minBandwidthHz: null, unknownPlugins: [] });
    expect(receiverNeeds({ a: { plugin: 'gone', source: { device: RTL } } }, RTL, [])).toEqual({
      receptions: ['a'],
      minSampleRate: null,
      minBandwidthHz: null,
      unknownPlugins: ['gone'],
    });
  });
});

describe('the suggested sample rate', () => {
  it('is the smallest accepted rate at or above the need', () => {
    expect(suggestedRate({ kind: 'list', values: [3_000_000, 1_500_000, 6_000_000] }, 2_000_000)).toBe(3_000_000);
    expect(suggestedRate({ kind: 'ranges', ranges: [{ min: 225_001, max: 300_000, step: null }, { min: 900_001, max: 3_200_000, step: null }] }, 2_000_000)).toBe(2_000_000);
  });

  it('is none when no accepted rate meets the need, or nothing is needed', () => {
    expect(suggestedRate({ kind: 'list', values: [250_000] }, 2_000_000)).toBeNull();
    expect(suggestedRate({ kind: 'list', values: [250_000] }, null)).toBeNull();
  });
});

describe('the network use of a format', () => {
  it('counts the bytes of I and Q', () => {
    expect(bytesPerSample('cu8')).toBe(2);
    expect(bytesPerSample('cs16')).toBe(4);
    expect(bytesPerSample('cf32')).toBe(8);
    expect(bytesPerSample('other')).toBeNull();
    // 2.4 MS/s as 8-bit is 38.4 Mbit/s (ADR-034 decision 8); as 16-bit twice that.
    expect(streamBitsPerSecond(2_400_000, 'cu8')).toBe(38_400_000);
    expect(streamBitsPerSecond(2_400_000, 'cs16')).toBe(76_800_000);
  });
});
