// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { QR_LONGEST, qrModules } from './qrCode';
import { readQr } from './readQr.testkit';

describe('the QR code', () => {
  it('reads back what was written, in every size', () => {
    for (const length of [1, 17, 18, 32, 33, 53, 54, 78, 79, QR_LONGEST]) {
      const text = 'https://station.example/simple/antenna/phone'.repeat(3).slice(0, length);
      const code = qrModules(text);
      expect(code).not.toBeNull();
      expect(readQr(code ?? []), String(length)).toEqual({ text, damaged: false });
    }
  });

  it('refuses a text that does not fit', () => {
    expect(qrModules('a'.repeat(QR_LONGEST + 1))).toBeNull();
  });
});
