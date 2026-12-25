// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { SdrCapabilitiesAnswer, SdrDevice } from '../../api/types';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { useStation } from '../useStation';

/** What a receiver can do. One never opened is asked once; one in use, or that does not answer, stays unknown. */
export function useReceiverCapabilities(id: string | null, device: SdrDevice | null, mayAsk: boolean): RequestResult<SdrCapabilitiesAnswer | null> {
  const { api } = useStation().services;
  const free = device?.availability.state === 'free';
  return useRequest(
    useCallback(
      async (signal: AbortSignal) => {
        if (id === null) return null;
        const answer = await api.getSdrCapabilities(id, { signal });
        if (answer.source !== 'unknown' || !mayAsk || !free) return answer;
        return api.probeSdrDevice(id, { signal }).catch(() => answer);
      },
      [api, id, mayAsk, free],
    ),
  );
}
