// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import type { RetentionApi, RetentionPolicy } from '../../api/retention';
import type { MonitorSnapshot, ProductItem } from '../../api/types';
import { bytesPerDay, diskSpace, gigabytes, keepPictures, keptDays } from './pictureTime';

const policy = (value: number, unit: 'hours' | 'days' | 'weeks', enabled = true) =>
  ({ id: 'composite-usrg-geocolor', name: 'Short', enabled, maxAge: { value, unit }, satellites: [], productTypes: [], statuses: [] }) as unknown as RetentionPolicy;

const volumes = (...disks: readonly (readonly [percent: number, availableBytes: number])[]) =>
  ({
    measurements: disks.flatMap(([percent, available], index) => [
      { name: `storage.volume${String(index)}_used_percent`, value: percent, thresholds: { warning: 85, error: 95 } },
      { name: `storage.volume${String(index)}_available_bytes`, value: available, thresholds: null },
    ]),
  }) as unknown as MonitorSnapshot;

describe('how long the pictures are kept', () => {
  it('reads the policy of the station in days', () => {
    expect(keptDays([policy(2, 'days')])).toBe(2);
    expect(keptDays([policy(1, 'weeks')])).toBe(7);
    expect(keptDays([policy(36, 'hours')])).toBe(1.5);
    expect(keptDays([policy(2, 'days', false)])).toBeNull();
    expect(keptDays([])).toBeNull();
  });

  it('says the space of the approved screen until the station has pictures of its own', () => {
    const typical = bytesPerDay([]);
    expect([2, 7, 30].map((days) => gigabytes(days, typical))).toEqual([5, 17, 71]);
    const picture = (time: string) => ({ time, sizeBytes: 20e6 }) as ProductItem;
    // One picture of 20 MB each hour.
    expect(bytesPerDay(['2026-12-24T10:00:00Z', '2026-12-24T12:00:00Z', '2026-12-24T11:00:00Z'].map(picture))).toBe(480e6);
  });

  it('saves, previews and enables the policy of both pictures', async () => {
    const save = vi.fn(() => Promise.resolve({}));
    const enable = vi.fn(() => Promise.resolve({}));
    const retention = {
      saveRetentionPolicy: save,
      previewRetentionPolicy: (id: string) => Promise.resolve({ digest: `digest of ${id}` }),
      enableRetentionPolicy: enable,
    } as unknown as RetentionApi;
    await keepPictures(retention, [policy(2, 'days')], 30);
    expect(save.mock.calls).toMatchObject([
      ['composite-usrg-geocolor', { name: 'Short', rule: 'usrg-geocolor', limit: 30, unit: 'days', criterion: 'maxAge' }],
      ['composite-usrg-geocolor-himawari9', { rule: 'usrg-geocolor-himawari9', limit: 30 }],
    ]);
    expect(enable.mock.calls).toEqual([
      ['composite-usrg-geocolor', 'digest of composite-usrg-geocolor'],
      ['composite-usrg-geocolor-himawari9', 'digest of composite-usrg-geocolor-himawari9'],
    ]);
  });
});

describe('the space on the disk', () => {
  it('is the fullest of the disks', () => {
    expect(diskSpace(volumes([31, 500e9], [40, 300e9]))).toEqual({ usedPercent: 40, availableBytes: 300e9, almostFull: false });
    expect(diskSpace(volumes())).toBeNull();
  });

  it('is almost full past the error limit, or past the warning with little left', () => {
    expect(diskSpace(volumes([86, 140e9]))?.almostFull).toBe(false);
    expect(diskSpace(volumes([86, 4e9]))?.almostFull).toBe(true);
    expect(diskSpace(volumes([96, 40e9]))?.almostFull).toBe(true);
  });
});
