// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { SatelliteList } from '../../api/types';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { satelliteChoices, type SatelliteChoice } from '../../modules/configuration/simpleSetup';
import { offerOf, type SatelliteOffer } from './satelliteOffer';
import type { Place } from './stationDocument';

export interface OfferData {
  readonly offer: SatelliteOffer;
  readonly choices: readonly SatelliteChoice[];
  readonly list: SatelliteList;
}

/** The satellites, what the application receives of them, and where they are in the sky of the station. */
export function useOffer(
  api: Pick<ApiClient, 'getSatellites' | 'getPlugins' | 'getPlugin' | 'getSatelliteOffer'>,
  place: Place | null,
): RequestResult<OfferData> {
  const latitude = place?.latitude ?? null;
  const longitude = place?.longitude ?? null;
  const load = useCallback(
    async (signal: AbortSignal): Promise<OfferData> => {
      const [answer, list, plugins] = await Promise.all([api.getSatelliteOffer({ signal }), api.getSatellites({ signal }), api.getPlugins({ signal })]);
      const usable = plugins.plugins.flatMap((plugin) =>
        plugin.id !== null && (plugin.state === 'available' || plugin.state === 'running') ? [plugin.id] : [],
      );
      const details = await Promise.all(usable.map((id) => api.getPlugin(id, { signal })));
      const choices = satelliteChoices(list.profiles, details.flatMap((detail) => (detail.metadata === null ? [] : [detail.metadata])));
      return { offer: offerOf(answer, list.profiles, choices), choices, list };
    },
    // The station calculates from its registered place: a change of the place asks again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, latitude, longitude],
  );
  return useRequest(load);
}
