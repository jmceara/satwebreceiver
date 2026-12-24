// SPDX-License-Identifier: GPL-3.0-or-later

import type { SatelliteProfileView } from '../../api/types';
import type { SatelliteChoice } from '../../modules/configuration/simpleSetup';

/**
 * Which satellites the Simple mode lets a person choose, and the best one (ADR-046, decision 4). The elevations are the
 * ones the station calculates (`GET /api/v1/antenna/pointing`). Task 440 moves the whole rule to the station; this
 * module then only draws its answer.
 */

/** Below this elevation a satellite is too close to the horizon to be received. */
export const LOWEST_ELEVATION_DEG = 5;
/** Below this one it needs a clear horizon. */
export const CLEAR_HORIZON_DEG = 15;
/** The one kind of signal the application receives with a small dish and was tested with; the others are still being tested. */
const READY_PROTOCOL = 'goes-hrit';

/** The order of the ones that cannot be chosen: the nearest to what the application receives first, the ones that pass last. */
function rankOf({ profile }: SatelliteProfileView): number {
  if (profile.orbit.type !== 'geostationary') return 3;
  if (!profile.transmissions.some((transmission) => transmission.plugin === READY_PROTOCOL)) return 2;
  return profile.status.value === 'transmitting' ? 0 : 1;
}

/** Why a satellite cannot be chosen now. */
export type RefusalReason = 'notTransmitting' | 'belowHorizon' | 'onHorizon' | 'testingPasses' | 'testingLargeDish' | 'testing';

export interface OfferedSatellite {
  readonly choice: SatelliteChoice;
  /** `null` without a location, or when the station could not calculate it. */
  readonly elevationDeg: number | null;
}

export interface RefusedSatellite {
  readonly view: SatelliteProfileView;
  readonly reason: RefusalReason;
}

export interface SatelliteOffer {
  /** Highest first. */
  readonly offered: readonly OfferedSatellite[];
  readonly refused: readonly RefusedSatellite[];
  /** The highest one; `null` without a location or when none can be received. */
  readonly best: OfferedSatellite | null;
}

function refusalOf(view: SatelliteProfileView, ready: boolean, elevationDeg: number | null): RefusalReason | null {
  if (view.profile.status.value !== 'transmitting') return 'notTransmitting';
  if (view.profile.orbit.type !== 'geostationary') return 'testingPasses';
  if (elevationDeg !== null && elevationDeg < 0) return 'belowHorizon';
  if (elevationDeg !== null && elevationDeg < LOWEST_ELEVATION_DEG) return 'onHorizon';
  if (ready) return null;
  return view.profile.transmissions.some((transmission) => transmission.plugin === 'himawaricast') ? 'testingLargeDish' : 'testing';
}

export function offerOf(
  views: readonly SatelliteProfileView[],
  choices: readonly SatelliteChoice[],
  /** By satellite; empty without a location. */
  elevations: ReadonlyMap<string, number>,
): SatelliteOffer {
  const offered: OfferedSatellite[] = [];
  const refused: RefusedSatellite[] = [];
  for (const view of views) {
    if (view.profile.synthetic) continue;
    const choice = choices.find((candidate) => candidate.view.profile.id === view.profile.id);
    const elevationDeg = elevations.get(view.profile.id) ?? null;
    const reason = refusalOf(view, choice?.plugin.protocol === READY_PROTOCOL, elevationDeg);
    if (reason === null && choice !== undefined) offered.push({ choice, elevationDeg });
    else refused.push({ view, reason: reason ?? 'testing' });
  }
  offered.sort(
    (a, b) => (b.elevationDeg ?? -90) - (a.elevationDeg ?? -90) || b.choice.view.profile.name.localeCompare(a.choice.view.profile.name),
  );
  refused.sort((a, b) => rankOf(a.view) - rankOf(b.view) || b.view.profile.name.localeCompare(a.view.profile.name));
  const first = offered[0];
  return { offered, refused, best: first !== undefined && first.elevationDeg !== null ? first : null };
}

/** The satellites whose elevation decides something: the ones that stay at one place in the sky and transmit. */
export function measuredSatellites(views: readonly SatelliteProfileView[]): string[] {
  return views
    .filter(({ profile }) => !profile.synthetic && profile.orbit.type === 'geostationary' && profile.status.value === 'transmitting')
    .map(({ profile }) => profile.id);
}

/** The name without the technical part in parentheses: "GOES-19 (GOES-East)" is GOES-19. */
export function shortName(view: SatelliteProfileView): string {
  return view.profile.name.replace(/\s*\([^)]*\)\s*$/, '');
}
