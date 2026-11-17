// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The rules of the playback of an animation (task 221): which frame comes next, how long a frame is
 * shown, and the frames that are left out. Pure functions; `AnimationPlayer` and the tests use them.
 */
import { useCallback, useEffect, useRef, useState } from 'react';

import type { ProductStatus } from '../../api/types';
import type { PlaybackMode } from './series';

/** The frame shown and the way the playback goes (`rock` reverses at the ends). */
export interface Cursor {
  readonly index: number;
  readonly direction: 1 | -1;
}

/** Dwell times on the last frame offered, in milliseconds. */
export const DWELL_CHOICES: readonly number[] = [0, 500, 1000, 2000];
export const DEFAULT_DWELL_MS = 1000;

/** The time a frame is shown at `fps` frames per second, in milliseconds. */
export function frameIntervalMs(fps: number): number {
  return 1000 / Math.max(1, fps);
}

/** How long the frame of `cursor` is shown: the interval, plus the dwell on the last frame. */
export function holdMs(cursor: Cursor, count: number, intervalMs: number, dwellMs: number): number {
  return cursor.index === count - 1 ? intervalMs + dwellMs : intervalMs;
}

/** Whether a frame is one the playback leaves out when asked to: received incompletely or still being received. */
export function isIncompleteStatus(status: ProductStatus): boolean {
  return status === 'incomplete' || status === 'in_progress';
}

/**
 * The frame after `cursor`. In `loop` mode the last frame is followed by the first; in `rock` mode the
 * direction reverses at both ends and the end frame is shown once per pass. Frames that are not
 * `usable` are passed over; when no frame is usable, the cursor stays where it is.
 */
export function nextCursor(
  cursor: Cursor,
  count: number,
  usable: (index: number) => boolean,
  mode: PlaybackMode,
): Cursor {
  if (count < 2) return cursor;
  let { index, direction } = cursor;
  for (let attempt = 0; attempt < 2 * count; attempt += 1) {
    if (mode === 'loop') {
      index = (index + 1) % count;
      direction = 1;
    } else {
      if (index + direction >= count || index + direction < 0) direction = direction === 1 ? -1 : 1;
      index += direction;
    }
    // The frame already shown is not "next": a bounce off a frame that is left out passes over it too.
    if (index !== cursor.index && usable(index)) return { index, direction };
  }
  return cursor;
}

/** A frame number kept inside a series of `count` frames. */
export function clampIndex(index: number, count: number): number {
  return Math.min(Math.max(0, index), Math.max(0, count - 1));
}

export interface PlaybackSettings {
  /** Frames in the series. */
  readonly count: number;
  readonly fps: number;
  readonly dwellMs: number;
  readonly mode: PlaybackMode;
  /** Whether the playback may show a frame (it passes over the others). */
  readonly usable: (index: number) => boolean;
}

export interface Playback {
  readonly index: number;
  readonly playing: boolean;
  /** The person has played, paused, stepped or moved the timeline. */
  readonly touched: boolean;
  readonly play: () => void;
  readonly pause: () => void;
  readonly toggle: () => void;
  /** One frame back or forward, never past the ends; it pauses the playback. */
  readonly step: (delta: 1 | -1) => void;
  /** Shows a frame and pauses the playback. */
  readonly seek: (index: number) => void;
  /** Starts the playback from the first frame (no person's action: `touched` stays as it is). */
  readonly restart: () => void;
}

/**
 * The state of a playback: the frame shown and whether it advances. It advances with
 * `requestAnimationFrame`, one frame when the time the frame is held has passed (`frameIntervalMs`,
 * plus the dwell on the last frame), and stops while the tab is hidden: it resumes when the tab is
 * shown again if it was playing. The series is fixed for the life of the hook: a new series is a new
 * hook (a `key`).
 */
export function usePlayback({ count, fps, dwellMs, mode, usable }: PlaybackSettings): Playback {
  const [index, setIndex] = useState(() => clampIndex(count - 1, count));
  const [playing, setPlaying] = useState(false);
  const [touched, setTouched] = useState(false);
  const indexRef = useRef(index);
  const directionRef = useRef<1 | -1>(1);
  const usableRef = useRef(usable);
  const resumeRef = useRef(false);
  useEffect(() => {
    usableRef.current = usable;
  });

  const show = useCallback((next: number) => {
    indexRef.current = next;
    setIndex(next);
  }, []);

  useEffect(() => {
    if (!playing || count < 2) return undefined;
    const intervalMs = frameIntervalMs(fps);
    let handle = 0;
    let since: number | null = null;
    const tick = (now: number) => {
      since ??= now;
      const cursor: Cursor = { index: indexRef.current, direction: directionRef.current };
      const hold = holdMs(cursor, count, intervalMs, dwellMs);
      if (now - since >= hold) {
        const next = nextCursor(cursor, count, usableRef.current, mode);
        // The remainder is kept so the average speed is the chosen one; after a long stall the time starts over.
        since = now - since > 2 * hold ? now : since + hold;
        directionRef.current = next.direction;
        show(next.index);
      }
      handle = requestAnimationFrame(tick);
    };
    handle = requestAnimationFrame(tick);
    return () => {
      cancelAnimationFrame(handle);
    };
  }, [playing, count, fps, dwellMs, mode, show]);

  useEffect(() => {
    const onVisibility = () => {
      if (document.hidden) {
        resumeRef.current = resumeRef.current || playing;
        setPlaying(false);
      } else if (resumeRef.current) {
        resumeRef.current = false;
        setPlaying(true);
      }
    };
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [playing]);

  const touch = useCallback(() => {
    setTouched(true);
    resumeRef.current = false;
  }, []);
  const pause = useCallback(() => {
    touch();
    setPlaying(false);
  }, [touch]);
  const play = useCallback(() => {
    touch();
    if (count > 1) setPlaying(true);
  }, [touch, count]);
  const toggle = useCallback(() => {
    touch();
    setPlaying((value) => (count > 1 ? !value : false));
  }, [touch, count]);
  const seek = useCallback(
    (next: number) => {
      pause();
      show(clampIndex(next, count));
    },
    [pause, show, count],
  );
  const step = useCallback(
    (delta: 1 | -1) => {
      seek(indexRef.current + delta);
    },
    [seek],
  );
  const restart = useCallback(() => {
    directionRef.current = 1;
    show(0);
    if (count > 1) setPlaying(true);
  }, [show, count]);

  return { index, playing, touched, play, pause, toggle, step, seek, restart };
}
