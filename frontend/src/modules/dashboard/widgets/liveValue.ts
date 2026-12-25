// SPDX-License-Identifier: GPL-3.0-or-later

import type { Measurement } from '../../../api/types';

/** The live value of a measurement: a number the monitor really measured, else `null`. */
export function liveValueOf(measurement: Measurement | undefined): number | null {
  if (measurement === undefined || measurement.provenance === 'unavailable') return null;
  return typeof measurement.value === 'number' ? measurement.value : null;
}
