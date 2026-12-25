// SPDX-License-Identifier: GPL-3.0-or-later

import type { ConfigDocument } from '../../api/types';
import { placeOf, rememberedSatellite } from '../settings/stationDocument';

/** The steps of the first run that ask something, in order. */
export const FIRST_RUN_STEPS = ['place', 'satellite', 'receiver'] as const;
export type FirstRunStep = (typeof FIRST_RUN_STEPS)[number];
/** With the antenna and the first picture, which follow the questions. */
export const FIRST_RUN_TOTAL = FIRST_RUN_STEPS.length + 2;

/** Where the first run continues: every answer is kept by the station, so any browser goes on from the first one missing. */
export function firstMissingStep(document: ConfigDocument): FirstRunStep {
  // The satellite is asked after the place: with a satellite, the place was skipped on purpose.
  if (rememberedSatellite(document) !== null) return 'receiver';
  return placeOf(document) === null ? 'place' : 'satellite';
}
