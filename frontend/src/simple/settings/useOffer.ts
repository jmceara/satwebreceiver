// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { SatelliteList } from '../../api/types';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { satelliteChoices, type SatelliteChoice } from '../../modules/configuration/simpleSetup';
import { measuredSatellites, offerOf, type SatelliteOffer } from './satelliteOffer';
import type { Place } from './stationDocument';

export interface OfferData {
  readonly offer: SatelliteOffer;
  readonly choices: readonly SatelliteChoice[];
  readonly list: SatelliteList;
}

/** The satellites, what the application receives of them, and where they are in the sky of the station. */
export function useOffer(
  api: Pick<ApiClient, 'getSatellites' | 'getPlugins' | 'getPlugin' | 'getPointing'>,
  place: Place | null,
): RequestResult<OfferData> {
  const latitude = place?.latitude ?? null;
  const longitude = place?.longitude ?? null;
  const load = useCallback(
    async (signal: AbortSignal): Promise<OfferData> => {
      const [list, plugins] = await Promise.all([api.getSatellites({ signal }), api.getPlugins({ signal })]);
      const usable = plugins.plugins.flatMap((plugin) =>
        plugin.id !== null && (plugin.state === 'available' || plugin.state === 'running') ? [plugin.id] : [],
      );
      const details = await Promise.all(usable.map((id) => api.getPlugin(id, { signal })));
      const choices = satelliteChoices(list.profiles, details.flatMap((detail) => (detail.metadata === null ? [] : [detail.metadata])));
      const elevations = new Map<string, number>();
      // The station calculates from its registered place: a change of the place asks again.
      if (latitude !== null && longitude !== null) {
        await Promise.all(
          measuredSatellites(list.profiles).map((id) =>
            api.getPointing({ satellite: id }, { signal }).then(
              (pointing) => elevations.set(id, pointing.elevation.geometricDeg),
              // Without the calculation the satellite is offered without a claim about its height.
              () => undefined,
            ),
          ),
        );
      }
      return { offer: offerOf(list.profiles, choices, elevations), choices, list };
    },
    [api, latitude, longitude],
  );
  return useRequest(load);
}
