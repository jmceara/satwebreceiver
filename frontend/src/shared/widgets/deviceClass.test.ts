// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { deviceClass } from './deviceClass';

describe('the device class', () => {
  it.each([
    [390, 844, true, 'phone'],
    [767, 900, false, 'phone'],
    [768, 1024, false, 'tablet'],
    [820, 1180, true, 'tablet'],
    [1099, 800, false, 'tablet'],
    [1100, 800, false, 'pc'],
    [1440, 900, false, 'pc'],
    [844, 390, true, 'phone'],
    [1000, 450, true, 'phone'],
    [1000, 450, false, 'tablet'],
  ] as const)('%i x %i, coarse pointer %s, is a %s', (width, height, coarse, expected) => {
    expect(deviceClass(width, height, coarse)).toBe(expected);
  });
});
