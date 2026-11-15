// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type RefObject } from 'react';

import type { SocketClient, SpectrumSubscription } from '../../api/socket';
import type { FrameQuality, SpectrumFrame } from '../../api/spectrumFrame';
import type { SocketServerError } from '../../api/types';
import { frameMaxLevel } from '../../components/spectrumPlot';

/** Bins asked for each frame: the default of the channel, enough for a screen of any width. */
export const REQUEST_WIDTH = 1024;

/** How often the readout (rate, peak, center) is refreshed, in milliseconds. */
const READOUT_INTERVAL_MS = 500;

export type StreamState = 'idle' | 'waiting' | 'live' | 'stale' | 'refused';

/** What the screen shows next to the plot; it changes a few times a second, not with each frame. */
export interface SpectrumReadout {
  readonly state: StreamState;
  /** The server's refusal while `state` is `refused`. */
  readonly error: SocketServerError | null;
  readonly centerHz: number | null;
  readonly spanHz: number | null;
  /** Frames received per second, measured over the last interval. */
  readonly framesPerSecond: number | null;
  /** Level of the loudest bin of the last frame, dBFS. */
  readonly peakDb: number | null;
  /** Noise floor the server estimated for the last frame, dBFS (null before one, or from an older server). */
  readonly noiseFloorDb: number | null;
  /** Measurement of the selected quality band on the last frame (null without a band or from an older server). */
  readonly quality: FrameQuality | null;
  /** Frames the server replaced before they reached this client, since the subscription. */
  readonly dropped: number;
  /** The last frame followed a retune, a reconfiguration or lost samples. */
  readonly discontinuity: boolean;
}

const IDLE: SpectrumReadout = {
  state: 'idle',
  error: null,
  centerHz: null,
  spanHz: null,
  framesPerSecond: null,
  peakDb: null,
  noiseFloorDb: null,
  quality: null,
  dropped: 0,
  discontinuity: false,
};

export interface SpectrumStream {
  /** The latest frame; the renderer reads it at its own pace. */
  readonly frameRef: RefObject<SpectrumFrame | null>;
  readonly readout: SpectrumReadout;
}

/** Whether the page is in front: a hidden tab stops asking for frames. */
export function usePageVisible(): boolean {
  const [visible, setVisible] = useState(() => document.visibilityState !== 'hidden');
  useEffect(() => {
    const onChange = () => {
      setVisible(document.visibilityState !== 'hidden');
    };
    document.addEventListener('visibilitychange', onChange);
    return () => {
      document.removeEventListener('visibilitychange', onChange);
    };
  }, []);
  return visible;
}

/**
 * The spectrum frames of a device. Frames are kept in a ref (only the latest is drawn) and the
 * readout is refreshed twice a second, so the interface does not render once per frame. The
 * subscription exists only while `active` and the page is visible: pausing, or hiding the tab,
 * releases it and the server stops sending. The last frame stays in the ref. `onFrame` sees every
 * frame received (the single subscription of the connection feeds the spectrum and the waterfall). The caller keys the component by device, so a frame
 * never outlives the device it came from.
 */
export function useSpectrumStream(
  socket: Pick<SocketClient, 'subscribeSpectrum'>,
  device: string | null,
  active: boolean,
  maxFps?: number,
  onFrame?: (frame: SpectrumFrame) => void,
): SpectrumStream {
  const frameRef = useRef<SpectrumFrame | null>(null);
  // The listener of every frame (the waterfall keeps them); a ref, so changing it never resubscribes.
  const listener = useRef(onFrame);
  useEffect(() => {
    listener.current = onFrame;
  });
  const [readout, setReadout] = useState<SpectrumReadout>(IDLE);
  const visible = usePageVisible();
  const subscribed = device !== null && active && visible;

  useEffect(() => {
    if (!subscribed) return;
    let state: StreamState = 'waiting';
    let error: SocketServerError | null = null;
    let received = 0;
    let dropped = 0;
    let lastFrame: SpectrumFrame | null = null;
    let since = performance.now();
    const publish = () => {
      const now = performance.now();
      const seconds = Math.max(0.001, (now - since) / 1000);
      const rate = received / seconds;
      received = 0;
      since = now;
      const frame = lastFrame;
      setReadout({
        state,
        error,
        centerHz: frame?.centerHz ?? null,
        spanHz: frame?.spanHz ?? null,
        framesPerSecond: state === 'live' ? rate : null,
        peakDb: frame === null ? null : frameMaxLevel(frame),
        noiseFloorDb: frame?.noiseFloorDb ?? null,
        quality: frame?.quality ?? null,
        dropped,
        discontinuity: frame?.discontinuity ?? false,
      });
    };
    const subscription: SpectrumSubscription = { device, width: REQUEST_WIDTH };
    if (maxFps !== undefined) subscription.maxFps = maxFps;
    const stop = socket.subscribeSpectrum(subscription, {
      onFrame: (frame) => {
        frameRef.current = frame;
        listener.current?.(frame);
        lastFrame = frame;
        received += 1;
        dropped += frame.dropped;
        state = 'live';
      },
      onStale: () => {
        state = 'stale';
      },
      onSubscribed: () => {
        state = 'waiting';
        error = null;
      },
      onError: (serverError) => {
        state = 'refused';
        error = serverError;
        publish();
      },
    });
    const timer = setInterval(publish, READOUT_INTERVAL_MS);
    publish();
    return () => {
      clearInterval(timer);
      stop();
    };
  }, [socket, device, subscribed, maxFps]);

  // Without a subscription nothing arrives: the last numbers stay, the state says so.
  const shown: SpectrumReadout = subscribed ? readout : { ...readout, state: 'idle', error: null };
  return { frameRef, readout: shown };
}
