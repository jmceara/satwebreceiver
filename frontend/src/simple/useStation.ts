// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext, useEffect, useState } from 'react';

import type { ApiClient } from '../api/client';
import type { RetentionApi } from '../api/retention';
import type { SocketClient } from '../api/socket';
import type { AlignmentSignal, PipelineSummary, SdrDevice } from '../api/types';
import { useConnection } from '../api/connection';
import { lockAfter, NO_LOCK, type DecoderLock } from '../modules/antenna-alignment/signal';
import { usePipelines, type PipelinesState } from '../modules/pipeline-manager/usePipelines';
import { useSdrDevices, type SdrDevicesState } from '../modules/sdr/useSdrDevices';
import { usePageVisible } from '../modules/spectrum/useSpectrumStream';
import { levelOf, NO_LEVEL, type SignalLevel } from './antenna/level';
import { mainReception, signalOf, type SimpleSignal } from './reception';

/** Between two readings of the signal for the header: it is a word, not a meter. */
const SIGNAL_INTERVAL_MS = 5_000;

/** What the Simple mode needs from the application; tests pass a simulated one. */
export interface SimpleServices {
  readonly api: ApiClient;
  readonly socket: Pick<SocketClient, 'subscribe'>;
  readonly retention: RetentionApi;
}

export interface Station {
  readonly services: SimpleServices;
  readonly devices: SdrDevicesState;
  readonly pipelines: PipelinesState;
  readonly reception: PipelineSummary | null;
  /** The receiver of the reception. */
  readonly device: SdrDevice | null;
  readonly signal: SimpleSignal;
  /** When this page saw the signal go away; `null` while there is one, or when it was gone before the page opened. */
  readonly lostAt: number | null;
  /** The figures behind the word, from the same reading. */
  readonly level: SignalLevel;
}

export const StationContext = createContext<Station | null>(null);

export function useStation(): Station {
  const value = useContext(StationContext);
  if (value === null) throw new Error('useStation must be used inside the frame of the Simple mode');
  return value;
}

/**
 * What every screen of the Simple mode reads of the station: one subscription for the frame and its screens. The signal
 * is read from the decoder only, so that a page left open costs the station nothing.
 */
export function useStationState(services: SimpleServices): Station {
  const { api } = services;
  const devices = useSdrDevices(services);
  const pipelines = usePipelines(services);
  const connection = useConnection();
  const visible = usePageVisible();
  const [reading, setReading] = useState<{ readonly signal: AlignmentSignal; readonly lock: DecoderLock } | null>(null);
  const [failed, setFailed] = useState(false);

  const reception = pipelines.status === 'ready' ? mainReception(pipelines.list.instances) : null;
  const device = devices.status === 'ready' ? (devices.list.devices.find((candidate) => candidate.id === reception?.source) ?? null) : null;
  const wanted = visible && reception !== null;

  useEffect(() => {
    if (!wanted) return undefined;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | null = null;
    const read = () => {
      api.getAlignmentSignal(null, { signal: controller.signal }).then(
        (signal) => {
          if (controller.signal.aborted) return;
          setReading((previous) => ({ signal, lock: lockAfter(previous?.lock ?? NO_LOCK, signal) }));
          setFailed(false);
          timer = setTimeout(read, Math.max(SIGNAL_INTERVAL_MS, signal.minIntervalMs));
        },
        () => {
          if (controller.signal.aborted) return;
          setFailed(true);
          timer = setTimeout(read, SIGNAL_INTERVAL_MS);
        },
      );
    };
    read();
    return () => {
      controller.abort();
      if (timer !== null) clearTimeout(timer);
    };
  }, [api, wanted]);

  let signal: SimpleSignal;
  if (connection.stale || failed || devices.status === 'error' || pipelines.status === 'error') signal = 'unreachable';
  else if (devices.status === 'loading' || pipelines.status === 'loading') signal = 'checking';
  else signal = signalOf({ reception, device, signal: reading?.signal ?? null, synchronized: reading?.lock.synchronized ?? null });

  const [seen, setSeen] = useState<{ readonly received: boolean; readonly lostAt: number | null }>({ received: false, lostAt: null });
  const received = signal === 'good' || signal === 'weak';
  useEffect(() => {
    if (signal === 'checking' || signal === 'unreachable') return undefined;
    const at = Date.now();
    const timer = setTimeout(() => {
      setSeen((before) => (before.received === received ? before : { received, lostAt: received ? null : at }));
    }, 0);
    return () => {
      clearTimeout(timer);
    };
  }, [received, signal]);

  const level = signal === 'good' || signal === 'weak' ? levelOf(reading?.signal ?? null, reading?.lock.synchronized ?? null) : NO_LEVEL;

  return { services, devices, pipelines, reception, device, signal, lostAt: received ? null : seen.lostAt, level };
}
