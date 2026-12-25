// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import { ApiClientError } from '../../api/errors';
import type { ConfigDocument } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { placeOf, rememberedSatellite, type Place } from '../settings/stationDocument';
import { useStation } from '../useStation';
import type { Target } from './aim';

export interface AntennaTarget {
  /** `null` while an answer is missing. */
  readonly target: Target | null;
  /** What a person has to answer first, or `null`. */
  readonly missing: 'place' | 'satellite' | null;
  /** From map north to the north of a compass, degrees; `null` while the station cannot tell. */
  readonly declination: number | null;
  /** The name of the satellite, without what is between brackets. */
  readonly satellite: string;
  /** `null` for a person who may not see the settings. */
  readonly place: Place | null;
}

/** The refusals that mean that a person has to answer something first. */
const MISSING: Readonly<Record<string, 'place' | 'satellite'>> = {
  'pointing.station_not_registered': 'place',
  'pointing.no_target': 'satellite',
};

/** Where the antenna of this station must point, from the place and the satellite the station keeps. */
export function useTarget() {
  const { services, pipelines, reception } = useStation();
  const { api } = services;
  const seesStation = useCan('config.view');
  const ready = pipelines.status !== 'loading';
  const receiving = reception?.satellite ?? null;
  return useRequest(
    useCallback(
      async (signal: AbortSignal): Promise<AntennaTarget | null> => {
        if (!ready) return null;
        const document: ConfigDocument | null = seesStation ? await api.getConfig({ signal }) : null;
        const satellite = receiving ?? (document === null ? null : rememberedSatellite(document));
        const place = document === null ? null : placeOf(document);
        try {
          const answer = await api.getPointing(satellite === null ? {} : { satellite }, { signal });
          return {
            target: { azimuth: Math.round(answer.azimuth.trueDeg ?? 0) % 360, elevation: Math.round(answer.elevation.usedDeg) },
            missing: null,
            declination: answer.magneticDeclination?.deg ?? null,
            satellite: answer.satellite.name.replace(/\s*\([^)]*\)\s*$/, ''),
            place,
          };
        } catch (error) {
          const missing = error instanceof ApiClientError ? MISSING[error.code] : undefined;
          if (missing !== undefined) return { target: null, missing, declination: null, satellite: '', place };
          throw error;
        }
      },
      [api, ready, receiving, seesStation],
    ),
  );
}
