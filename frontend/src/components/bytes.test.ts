// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { formatNumber } from '../i18n/format';
import { formatBytes } from './bytes';

const en = (value: number, options?: Intl.NumberFormatOptions) => formatNumber('en', value, options);
const pt = (value: number, options?: Intl.NumberFormatOptions) => formatNumber('pt-BR', value, options);

describe('formatBytes', () => {
  it('uses binary units and the decimals of the language', () => {
    expect(formatBytes(0, en)).toBe('0 B');
    expect(formatBytes(1023, en)).toBe('1,023 B');
    expect(formatBytes(1024, en)).toBe('1 KiB');
    expect(formatBytes(96 * 1024 ** 2, en)).toBe('96 MiB');
    expect(formatBytes(3.5 * 1024 ** 3, en)).toBe('3.5 GiB');
    expect(formatBytes(3.5 * 1024 ** 3, pt)).toBe('3,5 GiB');
    expect(formatBytes(2 * 1024 ** 4, en)).toBe('2 TiB');
  });
});
