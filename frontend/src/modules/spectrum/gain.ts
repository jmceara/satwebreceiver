// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrAppliedGain, SdrGainRequest } from '../../api/types';
import type { GainDraft } from '../configuration/sdrEntry';

/** Milliseconds a change waits for the next one before it is sent: a slider drag is one command. */
export const GAIN_DEBOUNCE_MS = 300;

/** The editable form of the gain a device reports as applied; `null` when the status carries none. */
export function draftOfApplied(gain: SdrAppliedGain | undefined): GainDraft | null {
  if (gain === undefined) return null;
  if ('overallDb' in gain) return { mode: 'overall', db: gain.overallDb };
  if ('preset' in gain) return { mode: 'preset', name: gain.preset, index: gain.index };
  return {
    mode: 'stages',
    stages: gain.stages.map((stage) =>
      stage.db === null && stage.index !== null
        ? { stage: stage.stage, unit: 'index', value: stage.index }
        : { stage: stage.stage, unit: 'db', value: stage.db },
    ),
  };
}

/** The settings request of a draft; `null` while a value is still missing. */
export function requestOfDraft(draft: GainDraft): SdrGainRequest | null {
  switch (draft.mode) {
    case 'overall':
      return draft.db === null ? null : { overallDb: draft.db };
    case 'preset':
      return draft.index === null || draft.name === '' ? null : { preset: draft.name, index: draft.index };
    case 'stages': {
      const stages: ({ stage: string; db: number } | { stage: string; index: number })[] = [];
      for (const stage of draft.stages) {
        if (stage.value === null) return null;
        stages.push(stage.unit === 'db' ? { stage: stage.stage, db: stage.value } : { stage: stage.stage, index: stage.value });
      }
      return stages.length === 0 ? null : { stages };
    }
  }
}
