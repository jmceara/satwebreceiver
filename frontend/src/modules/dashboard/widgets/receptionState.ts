// SPDX-License-Identifier: GPL-3.0-or-later

import type { PipelineSummary } from '../../../api/types';

export type Reception = 'none' | 'stopped' | 'locked' | 'searching' | 'problem';

/** What the station is doing, from the state of the pipeline and the lock the demodulator reports. */
export function receptionOf(instance: PipelineSummary | undefined, locked: number | null): Reception {
  if (instance === undefined) return 'none';
  const { name } = instance.state;
  if (name === 'Error' || name === 'Warning') return locked === 1 ? 'locked' : 'problem';
  if (name === 'Stopped' || name === 'Available') return 'stopped';
  return locked === 1 ? 'locked' : 'searching';
}
