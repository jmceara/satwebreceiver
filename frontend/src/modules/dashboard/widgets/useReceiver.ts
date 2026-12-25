// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import { useRequest } from '../../../api/useRequest';
import { useCan } from '../../../app/permissions';
import { useWidgetServices } from './services';

/** The receiver the station listens with (the first that streams, else the first seen) and what it reports, read when the page opens. */
export function useReceiver() {
  const { content, sdr } = useWidgetServices();
  const allowed = useCan('sdr.view');
  const load = useCallback(
    async (signal: AbortSignal) => {
      if (!allowed) return null;
      const { devices } = await content.api.getSdrDevices({ signal });
      const device = devices.find((entry) => entry.availability.lifecycle?.toLowerCase() === 'streaming') ?? devices.find((entry) => entry.detected);
      if (device === undefined) return null;
      const status = await sdr.api.getSdrDeviceStatus(device.id, { signal }).catch(() => null);
      return { device, status };
    },
    [allowed, content, sdr],
  );
  return useRequest(load);
}
