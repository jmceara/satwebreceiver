// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import { useRequest } from '../../api/useRequest';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { runningBandOf } from './runningBand';

/** What the top bar of the Signal mode reads to name the satellite. */
export interface RunningSatelliteServices {
  readonly api: Pick<ApiClient, 'getSatellites' | 'getPipelines'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/**
 * The name of the satellite a running pipeline receives from `deviceId`, for the top bar of the full-screen Signal mode
 * (task 335); `null` when no pipeline runs on the receiver or the profile is not loaded.
 */
export function useRunningSatellite(services: RunningSatelliteServices, deviceId: string | null): string | null {
  const { api, socket } = services;
  const loadProfiles = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const profiles = useRequest(loadProfiles);
  const pipelines = usePipelines({ api, socket });
  if (deviceId === null) return null;
  return runningBandOf(pipelines.status === 'ready' ? pipelines.list : null, profiles.data, deviceId)?.satellite ?? null;
}
