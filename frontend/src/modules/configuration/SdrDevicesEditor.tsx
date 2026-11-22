// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import type { SdrCapabilitiesAnswer } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import type { SdrDeviceServices } from '../sdr/useSdrDevices';
import type { CapabilitiesView } from './SdrDeviceForm';

/** The first problem of the server at or under `path` of the entry `id`; `''` is the entry itself. */
export function problemFor(problems: Readonly<Record<string, string>>, id: string, path: string): string | undefined {
  const base = path === '' ? id : `${id}.${path}`;
  for (const [key, message] of Object.entries(problems)) {
    if (key === base) return message;
    if (path !== '' && (key.startsWith(`${base}.`) || key.startsWith(`${base}[`))) return message;
  }
  return undefined;
}

/** Whether the server reported any problem inside the entry. */
export function hasProblem(problems: Readonly<Record<string, string>>, id: string): boolean {
  return Object.keys(problems).some((key) => key === id || key.startsWith(`${id}.`));
}

/**
 * The capabilities of the device being edited: read from the server, read from the device by a
 * probe when they are not known and the device is free (once, on its own, and again on request),
 * and shown as what they are: live, last known or unknown.
 */
export function useCapabilities(
  api: SdrDeviceServices['api'],
  id: string,
  canProbe: boolean,
): { view: CapabilitiesView; probe: (() => void) | null; probing: boolean; reload: () => void } {
  const load = useCallback((signal: AbortSignal) => api.getSdrCapabilities(id, { signal }), [api, id]);
  const request = useRequest(load);
  const [probed, setProbed] = useState<{ readonly id: string; readonly answer: SdrCapabilitiesAnswer } | null>(null);
  const [probing, setProbing] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const attempted = useRef<string | null>(null);

  const probe = useCallback(() => {
    setProbing(true);
    setFailure(null);
    api.probeSdrDevice(id).then(
      (answer) => {
        setProbing(false);
        setProbed({ id, answer });
      },
      (error: unknown) => {
        setProbing(false);
        setFailure(error);
      },
    );
  }, [api, id]);

  const unknown = request.status === 'success' && request.data.source === 'unknown';
  useEffect(() => {
    if (unknown && canProbe && attempted.current !== id) {
      attempted.current = id;
      probe();
    }
  }, [unknown, canProbe, id, probe]);

  const answer = probed?.id === id ? probed.answer : request.data;
  let view: CapabilitiesView;
  if (answer !== null && answer.source !== 'unknown') view = { status: 'ready', answer };
  else if (failure !== null) view = { status: 'error', error: failure };
  else if (request.status === 'error') view = { status: 'error', error: request.error };
  else if (answer === null) view = { status: 'loading' };
  else view = { status: 'ready', answer };
  const reload = () => {
    setFailure(null);
    setProbed(null);
    attempted.current = null;
    request.reload();
  };
  return { view, probe: canProbe ? probe : null, probing, reload };
}
