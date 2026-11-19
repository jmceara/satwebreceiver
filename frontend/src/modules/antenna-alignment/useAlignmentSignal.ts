// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { AlignmentSignal } from '../../api/types';
import { usePageVisible } from '../spectrum/useSpectrumStream';
import { HISTORY_LIMIT, NO_LOCK, lockAfter, pushSample, sampleOf, type DecoderLock, type SignalSample } from './signal';

/** What the signal page needs from the application. */
export interface AlignmentSignalServices {
  readonly api: Pick<ApiClient, 'getAlignmentSignal'>;
  readonly socket: Pick<SocketClient, 'subscribeSpectrum'>;
}

/** Interval before the first answer says what the platform allows, milliseconds. */
const FIRST_INTERVAL_MS = 500;
/** Bins and rate of the subscription that keeps the spectrum measuring: the frames themselves are not used. */
const KEEP_ALIVE = { width: 16, maxFps: 4 } as const;

export interface AlignmentSignalState {
  /** The latest answer; `null` before the first. */
  readonly signal: AlignmentSignal | null;
  /** Whether the decoder is synchronized (its counter grew since the previous sample of it); `null` when it cannot say. */
  readonly decoderSynchronized: boolean | null;
  /** The latest readings, oldest first. */
  readonly history: readonly SignalSample[];
  /** The last request failed; the page keeps what it had and asks again. */
  readonly failed: boolean;
}

const EMPTY: AlignmentSignalState = { signal: null, decoderSynchronized: null, history: [], failed: false };

/**
 * The alignment signal while the page is open and in front: the resource is read at the interval it
 * names (the platform and the load decide, never faster than the server allows), and the spectrum of
 * the device is kept running by a subscription of the smallest width and rate, because the server
 * measures the selected band only while somebody watches the device. Nothing is read, and nothing
 * is subscribed, once the page is closed or hidden.
 */
export function useAlignmentSignal(
  { api, socket }: AlignmentSignalServices,
  device: string | null,
  /** A change of this value (the band was selected or cleared) asks for a reading at once. */
  refreshKey: number,
): AlignmentSignalState {
  const visible = usePageVisible();
  const [state, setState] = useState<AlignmentSignalState>(EMPTY);
  const lock = useRef<DecoderLock>(NO_LOCK);

  useEffect(() => {
    if (!visible) return undefined;
    if (device === null) return undefined;
    return socket.subscribeSpectrum({ device, ...KEEP_ALIVE }, { onFrame: () => undefined });
  }, [socket, device, visible]);

  useEffect(() => {
    if (!visible) return undefined;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | null = null;
    let interval = FIRST_INTERVAL_MS;
    const poll = () => {
      api.getAlignmentSignal(device, { signal: controller.signal }).then(
        (signal) => {
          if (controller.signal.aborted) return;
          interval = Math.max(signal.minIntervalMs, 1);
          lock.current = lockAfter(lock.current, signal);
          const { synchronized } = lock.current;
          setState((current) => ({
            signal,
            decoderSynchronized: synchronized,
            history: pushSample(current.history, sampleOf(signal, Date.now())).slice(-HISTORY_LIMIT),
            failed: false,
          }));
          timer = setTimeout(poll, interval);
        },
        () => {
          if (controller.signal.aborted) return;
          setState((current) => ({ ...current, failed: true }));
          // Back off while the server does not answer: the page keeps what it had.
          timer = setTimeout(poll, Math.min(interval * 2, 5_000));
        },
      );
    };
    poll();
    return () => {
      controller.abort();
      if (timer !== null) clearTimeout(timer);
    };
  }, [api, device, visible, refreshKey]);

  return state;
}
