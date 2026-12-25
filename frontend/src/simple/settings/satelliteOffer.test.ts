// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { isSatelliteOfferAnswer } from '../../api/guards';
import type { SatelliteOfferAnswer } from '../../api/types';
import { satelliteChoices } from '../../modules/configuration/simpleSetup';
import { GOES_PLUGIN, satellite } from '../../test/simpleSetupFixtures';
import { offerOf, shortName } from './satelliteOffer';

const EAST = satellite('goes-19', 'GOES-19 (GOES-East)', 'transmitting');
const WEST = satellite('goes-18', 'GOES-18 (GOES-West)', 'transmitting');
const VIEWS = [WEST, EAST];
const ANSWER: SatelliteOfferAnswer = {
  located: true,
  lowestElevationDeg: 5,
  best: 'goes-19',
  satellites: [
    { id: 'goes-19', name: EAST.profile.name, elevationDeg: 47.9, receivable: true, reason: null, needsClearHorizon: false },
    { id: 'goes-18', name: WEST.profile.name, elevationDeg: -8.9, receivable: false, reason: 'belowHorizon', needsClearHorizon: false },
  ],
};

describe('the satellites the Simple mode offers', () => {
  it('keeps the order, the best one and the reasons of the station', () => {
    const offer = offerOf(ANSWER, VIEWS, satelliteChoices(VIEWS, [GOES_PLUGIN]));
    expect(offer.offered.map(({ choice }) => choice.view.profile.id)).toEqual(['goes-19']);
    expect(offer.best).toBe(offer.offered[0]);
    expect(offer.refused).toEqual([{ view: WEST, reason: 'belowHorizon' }]);
    expect(shortName(EAST)).toBe('GOES-19');
  });

  it('does not offer a satellite whose support is switched off', () => {
    const offer = offerOf(ANSWER, VIEWS, []);
    expect(offer.offered).toEqual([]);
    expect(offer.best).toBeNull();
    expect(offer.refused[0]).toEqual({ view: EAST, reason: 'testing' });
  });

  it('accepts the answer of the station and refuses another shape', () => {
    expect(isSatelliteOfferAnswer(ANSWER)).toBe(true);
    expect(isSatelliteOfferAnswer({ ...ANSWER, satellites: [{ id: 'goes-19' }] })).toBe(false);
    expect(isSatelliteOfferAnswer({ ...ANSWER, satellites: [{ ...ANSWER.satellites[0], reason: 'tired' }] })).toBe(false);
  });
});
