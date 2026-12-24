// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { SatelliteProfileView } from '../../api/types';
import { satelliteChoices } from '../../modules/configuration/simpleSetup';
import { GOES_PLUGIN, satellite } from '../../test/simpleSetupFixtures';
import { measuredSatellites, offerOf, shortName } from './satelliteOffer';

const EAST = satellite('goes-19', 'GOES-19 (GOES-East)', 'transmitting');
const WEST = satellite('goes-18', 'GOES-18 (GOES-West)', 'transmitting');
const SPARE = satellite('goes-16', 'GOES-16 (GOES-R)', 'standby');
const withOther = (view: SatelliteProfileView, plugin: string, orbit: 'geostationary' | 'other'): SatelliteProfileView => ({
  ...view,
  profile: {
    ...view.profile,
    orbit: orbit === 'geostationary' ? view.profile.orbit : { type: 'other' },
    transmissions: view.profile.transmissions.map((transmission) => ({ ...transmission, plugin })),
  } as SatelliteProfileView['profile'],
});
const HIMAWARI = withOther(satellite('jcsat-2b', 'JCSAT-2B (HimawariCast)', 'transmitting'), 'himawaricast', 'geostationary');
const METEOR = withOther(satellite('meteor-m2-4', 'Meteor-M N2-4', 'transmitting'), 'meteor-lrpt', 'other');
const ALL = [SPARE, WEST, EAST, HIMAWARI, METEOR];

const offer = (elevations: Record<string, number>) => {
  const answer = offerOf(ALL, satelliteChoices(ALL, [GOES_PLUGIN]), new Map(Object.entries(elevations)));
  return {
    offered: answer.offered.map(({ choice }) => choice.view.profile.id),
    refused: answer.refused.map(({ view, reason }) => [view.profile.id, reason]),
    best: answer.best?.choice.view.profile.id ?? null,
  };
};

describe('the satellites the Simple mode offers', () => {
  it('chooses the highest one, and gives the reason of every other', () => {
    // São Paulo: only GOES-19 is in the sky.
    expect(offer({ 'goes-19': 47.8, 'goes-18': -8.9, 'jcsat-2b': -63 })).toEqual({
      offered: ['goes-19'],
      refused: [
        ['goes-18', 'belowHorizon'],
        ['goes-16', 'notTransmitting'],
        ['jcsat-2b', 'belowHorizon'],
        ['meteor-m2-4', 'testingPasses'],
      ],
      best: 'goes-19',
    });
  });

  it('offers both where both are high enough, the highest first', () => {
    expect(offer({ 'goes-19': 20, 'goes-18': 45, 'jcsat-2b': 6 })).toMatchObject({ offered: ['goes-18', 'goes-19'], best: 'goes-18' });
    // Five degrees is the lowest that can be received.
    expect(offer({ 'goes-19': 5, 'goes-18': 4.9 })).toMatchObject({ offered: ['goes-19'], best: 'goes-19' });
  });

  it('says when a satellite is on the horizon or needs a large dish', () => {
    const answer = offer({ 'goes-19': 50, 'goes-18': 3, 'jcsat-2b': 40 });
    expect(answer.refused).toContainEqual(['goes-18', 'onHorizon']);
    expect(answer.refused).toContainEqual(['jcsat-2b', 'testingLargeDish']);
  });

  it('has no best one without a location', () => {
    expect(offer({})).toMatchObject({ offered: ['goes-19', 'goes-18'], best: null });
  });

  it('asks the station only for the ones that stay in the sky and transmit', () => {
    expect(measuredSatellites(ALL)).toEqual(['goes-18', 'goes-19', 'jcsat-2b']);
    expect(shortName(EAST)).toBe('GOES-19');
  });
});
