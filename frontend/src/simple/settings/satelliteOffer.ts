// SPDX-License-Identifier: GPL-3.0-or-later

import type { SatelliteOfferAnswer, SatelliteProfileView, SatelliteRefusal } from '../../api/types';
import type { SatelliteChoice } from '../../modules/configuration/simpleSetup';

/**
 * Which satellites the Simple mode lets a person choose, and the best one (ADR-046, decision 4). The station decides
 * (`GET /api/v1/antenna/satellites`); here its answer meets the settings each satellite needs.
 */

export interface OfferedSatellite {
  readonly choice: SatelliteChoice;
  /** It sits low in the sky. */
  readonly needsClearHorizon: boolean;
}

export interface RefusedSatellite {
  readonly view: SatelliteProfileView;
  readonly reason: SatelliteRefusal;
}

export interface SatelliteOffer {
  /** Highest first. */
  readonly offered: readonly OfferedSatellite[];
  readonly refused: readonly RefusedSatellite[];
  /** The highest one; `null` without a location or when none can be received. */
  readonly best: OfferedSatellite | null;
}

export function offerOf(answer: SatelliteOfferAnswer, views: readonly SatelliteProfileView[], choices: readonly SatelliteChoice[]): SatelliteOffer {
  const offered: OfferedSatellite[] = [];
  const refused: RefusedSatellite[] = [];
  for (const { id, reason, needsClearHorizon } of answer.satellites) {
    const view = views.find((candidate) => candidate.profile.id === id);
    if (view === undefined) continue;
    const choice = choices.find((candidate) => candidate.view.profile.id === id);
    // Its support is switched off in this station: it cannot be received, whatever the sky says.
    if (reason === null && choice !== undefined) offered.push({ choice, needsClearHorizon });
    else refused.push({ view, reason: reason ?? 'testing' });
  }
  return { offered, refused, best: offered.find(({ choice }) => choice.view.profile.id === answer.best) ?? null };
}

/** The name without the technical part in parentheses: "GOES-19 (GOES-East)" is GOES-19. */
export function shortName(view: SatelliteProfileView): string {
  return view.profile.name.replace(/\s*\([^)]*\)\s*$/, '');
}
