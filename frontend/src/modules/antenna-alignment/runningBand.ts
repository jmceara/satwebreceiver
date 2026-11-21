// SPDX-License-Identifier: GPL-3.0-or-later

import type { PipelineList, SatelliteList } from '../../api/types';
import { DEFAULT_BAND_WIDTH_HZ } from '../spectrum/quality';

/** The band the running reception of a receiver is listening to (task 271). */
export interface RunningBand {
  /** The pipeline instance that is running. */
  readonly reception: string;
  /** The name of the satellite profile of the instance. */
  readonly satellite: string;
  /** The downlink frequency in effect (an operator override applies), hertz. */
  readonly centerHz: number;
  /** The width measured, hertz: a profile names the frequency, not the width of the signal. */
  readonly bandwidthHz: number;
}

/**
 * The band to measure for `deviceId` while a pipeline reads from it: the downlink of the satellite profile of the
 * running instance. `null` when no instance runs on the receiver, the instance has no satellite, or the profile is
 * not loaded: the operator then chooses the band.
 */
export function runningBandOf(
  pipelines: PipelineList | null,
  satellites: SatelliteList | null,
  deviceId: string,
): RunningBand | null {
  if (pipelines === null || satellites === null) return null;
  const instance = pipelines.instances.find(
    (entry) => entry.source === deviceId && entry.state.name === 'Running' && entry.satellite !== null,
  );
  if (instance === undefined) return null;
  const view = satellites.profiles.find((entry) => entry.profile.id === instance.satellite);
  const transmission = view?.effectiveTransmissions[0];
  if (view === undefined || transmission === undefined) return null;
  return {
    reception: instance.name,
    satellite: view.profile.name,
    centerHz: transmission.frequencyHz,
    bandwidthHz: DEFAULT_BAND_WIDTH_HZ,
  };
}
