// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { isColourVersion, isEnhancementList, isSavedEnhancement } from './enhancement';

const version = (changes: Record<string, unknown> = {}) => ({
  id: 'ab'.repeat(16),
  kind: 'enhanced',
  widthPx: 120,
  heightPx: 80,
  bitDepth: 8,
  channels: 1,
  sizeBytes: 1_000,
  createdAt: '2026-11-18T10:00:00.000Z',
  fileName: 'goes-19_derived-enhanced.png',
  checksum: 'f'.repeat(64),
  checksumAlgorithm: 'sha256',
  chain: [{ id: 'invert', version: 1, parameters: {} }],
  digest: 'abcd1234',
  available: true,
  ...changes,
});

describe('the channels of a stored version (task 251)', () => {
  it('are 1, 3 or 4 in the list and in the answer of a save', () => {
    for (const channels of [1, 3, 4]) {
      expect(isEnhancementList({ items: [version({ channels })], maxVersions: 100 })).toBe(true);
      expect(isSavedEnhancement({ created: true, version: version({ channels }) })).toBe(true);
    }
  });

  it('are refused when they are another number, not a number or missing', () => {
    for (const channels of [0, 2, 5, -1, 3.5, '3', null, undefined]) {
      expect(isEnhancementList({ items: [version({ channels })], maxVersions: 100 })).toBe(false);
      expect(isSavedEnhancement({ created: false, version: version({ channels }) })).toBe(false);
    }
  });

  it('tell a colour version from a grayscale one', () => {
    expect(isColourVersion({ channels: 1 })).toBe(false);
    expect(isColourVersion({ channels: 3 })).toBe(true);
    expect(isColourVersion({ channels: 4 })).toBe(true);
  });
});
