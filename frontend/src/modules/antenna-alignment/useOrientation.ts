// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import { HeadingFilter, ValueFilter, boresightOf, type MountEdge } from './phoneSensors';
import type { OrientationSource } from './phoneSources';

/** Where the sensors are: the cases the page explains one by one. */
export type SensorStatus =
  | 'insecure'
  | 'unsupported'
  | 'idle'
  | 'requesting'
  | 'denied'
  | 'waiting'
  | 'live'
  | 'noData';

/** The smoothed reading of the edge along the boresight, before any calibration offset. */
export interface SensorReading {
  /** From magnetic north, clockwise; `null` when the sensor is relative or the edge is vertical. */
  readonly headingDeg: number | null;
  readonly tiltDeg: number;
  /** Whether the heading is measured from magnetic north. */
  readonly absolute: boolean;
  /** The accuracy the platform reports, degrees; `null` when it gives none. */
  readonly accuracyDeg: number | null;
}

/** How long to wait for the first reading after the sensors start, milliseconds. */
export const FIRST_READING_MS = 3000;

/**
 * The orientation of the phone for the edge that lies along the boresight. It starts only when `start` is called
 * (from a click: some platforms ask a permission then), shows `insecure`, `unsupported`, `denied` and `noData`
 * as states of their own, and stops when the page is left.
 */
export function useOrientation(source: OrientationSource | null, edge: MountEdge) {
  const initial: SensorStatus = source === null || !source.available ? 'unsupported' : !source.secureContext ? 'insecure' : 'idle';
  const [status, setStatus] = useState<SensorStatus>(initial);
  const [reading, setReading] = useState<SensorReading | null>(null);
  const edgeRef = useRef(edge);
  const heading = useRef(new HeadingFilter());
  const tilt = useRef(new ValueFilter());
  const stop = useRef<(() => void) | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);

  // A new edge is a new direction: the smoothing starts again.
  useEffect(() => {
    edgeRef.current = edge;
    heading.current.reset();
    tilt.current.reset();
  }, [edge]);

  const halt = useCallback(() => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
    stop.current?.();
    stop.current = null;
  }, []);

  useEffect(() => halt, [halt]);

  const start = useCallback(async () => {
    if (source === null || !source.available || stop.current !== null) return;
    if (!source.secureContext) {
      setStatus('insecure');
      return;
    }
    setStatus('requesting');
    if (source.needsPermission && !(await source.requestPermission())) {
      setStatus('denied');
      return;
    }
    setStatus('waiting');
    stop.current = source.subscribe((sample) => {
      const boresight = boresightOf(sample, edgeRef.current);
      setReading({
        headingDeg: sample.absolute && boresight.headingDeg !== null ? heading.current.step(boresight.headingDeg) : null,
        tiltDeg: tilt.current.step(boresight.tiltDeg),
        absolute: sample.absolute,
        accuracyDeg: sample.accuracyDeg,
      });
      setStatus('live');
    });
    timer.current = setTimeout(() => {
      setStatus((current) => (current === 'waiting' ? 'noData' : current));
    }, FIRST_READING_MS);
  }, [source]);

  const pause = useCallback(() => {
    halt();
    setReading(null);
    setStatus((current) => (current === 'insecure' || current === 'unsupported' ? current : 'idle'));
  }, [halt]);

  return { status, reading, start, stop: pause };
}
