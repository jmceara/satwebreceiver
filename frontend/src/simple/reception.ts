// SPDX-License-Identifier: GPL-3.0-or-later

import type { AlignmentSignal, PipelineSummary, SdrDevice } from '../api/types';
import { VITERBI_GOAL, viterbiPerFrame } from '../modules/antenna-alignment/fieldQuality';
import { isActive } from '../modules/pipeline-manager/parameters';

/**
 * What the Simple mode says about the reception, from what the station reports. No component state and no JSX.
 *
 * - `checking`: the station did not answer yet.
 * - `unreachable`: the station does not answer this browser.
 */
export type SimpleSignal = 'checking' | 'good' | 'weak' | 'none' | 'unplugged' | 'unreachable';

/** The receptions of a satellite: a recording played back is not one. */
export function liveReceptions(instances: readonly PipelineSummary[]): PipelineSummary[] {
  return instances.filter((instance) => !instance.source.startsWith('file:'));
}

/** The reception the Simple mode speaks of: the one that runs, else the one that starts by itself, else the first. */
export function mainReception(instances: readonly PipelineSummary[]): PipelineSummary | null {
  const live = liveReceptions(instances);
  return live.find((instance) => isActive(instance.state.name)) ?? live.find((instance) => instance.autostart) ?? live[0] ?? null;
}

/**
 * The state of the signal in a word. Good is below 500 Viterbi corrections per frame, the one goal of the Simple mode
 * (ADR-046, decision 7). A decoder that lost the frames has no signal, whatever the last figure was.
 */
export function signalOf({
  reception,
  device,
  signal,
  synchronized,
}: {
  readonly reception: PipelineSummary | null;
  /** The receiver of the reception as the station lists it; `null` when it does not. */
  readonly device: SdrDevice | null;
  readonly signal: AlignmentSignal | null;
  /** Whether the decoder is in step with the frames; `null` when it cannot say yet. */
  readonly synchronized: boolean | null;
}): SimpleSignal {
  if (reception === null) return 'none';
  if (device?.detected !== true) return 'unplugged';
  if (!isActive(reception.state.name)) return 'none';
  if (signal === null) return 'checking';
  const corrections = viterbiPerFrame(signal.decoder.channelErrorRatePercent.value);
  if (signal.decoder.state !== 'available' || corrections === null || synchronized === false) return 'none';
  return corrections < VITERBI_GOAL ? 'good' : 'weak';
}
