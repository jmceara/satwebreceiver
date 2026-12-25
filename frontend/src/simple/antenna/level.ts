// SPDX-License-Identifier: GPL-3.0-or-later

import type { AlignmentSignal } from '../../api/types';
import { VITERBI_BEST, VITERBI_GOAL, VITERBI_WORST, viterbiPerFrame } from '../../modules/antenna-alignment/fieldQuality';

/** The strength of the signal in a word. */
export type LevelWord = 'none' | 'weak' | 'good' | 'excellent';

export interface SignalLevel {
  /** 0 to 100, whole. */
  readonly percent: number;
  /** Viterbi corrections per frame; `null` without a signal. */
  readonly corrections: number | null;
  readonly word: LevelWord;
}

export const NO_LEVEL: SignalLevel = { percent: 0, corrections: null, word: 'none' };
/** From here the signal is excellent, percent. */
const EXCELLENT = 90;

/**
 * One reading as the Simple mode shows it (ADR-046, decision 7): the percentage, the word and the corrections come from the same
 * figure of the decoder, so they always agree. The percentage is rounded down: 500 corrections, which are not good yet, are 78 %.
 * A decoder that lost the frames has no signal, whatever its last figure was.
 */
export function levelOf(signal: AlignmentSignal | null, synchronized: boolean | null): SignalLevel {
  if (signal === null || signal.decoder.state !== 'available' || synchronized === false) return NO_LEVEL;
  const corrections = viterbiPerFrame(signal.decoder.channelErrorRatePercent.value);
  if (corrections === null) return NO_LEVEL;
  const percent = Math.min(100, Math.floor((100 * (VITERBI_WORST - corrections)) / (VITERBI_WORST - VITERBI_BEST)));
  if (percent < 1) return NO_LEVEL;
  return { percent, corrections, word: corrections >= VITERBI_GOAL ? 'weak' : percent < EXCELLENT ? 'good' : 'excellent' };
}
