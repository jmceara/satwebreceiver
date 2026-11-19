// SPDX-License-Identifier: GPL-3.0-or-later

import type { AlignmentSignal } from '../api/types';

/** An alignment signal for the tests: the decoder counter (or none) and the SNR of the spectrum (or none). */
export function signalOf(counter: number | null, snr: number | null = 12): AlignmentSignal {
  const metric = (value: number | null) => ({ value, provenance: value === null ? null : 'estimate', sampledAt: null });
  return {
    time: '2026-11-19T12:00:00Z',
    minIntervalMs: 250,
    degradation: 'normal',
    spectrum: {
      state: snr === null ? 'waiting' : 'measuring',
      provenance: 'calculated',
      device: 'd',
      measuredAt: null,
      snrDb: snr,
      channelPowerDbfs: snr === null ? null : -40,
      level: snr === null ? null : 'usable',
    },
    decoder: {
      state: counter === null ? 'unavailable' : 'available',
      channelErrorRatePercent: metric(counter === null ? null : 2),
      signalLevelDbfs: metric(null),
      framesSynchronized: metric(counter),
      syncLosses: metric(null),
    },
  };
}
