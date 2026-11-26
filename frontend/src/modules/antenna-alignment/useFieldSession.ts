// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';

/** The key the history entry of the full-screen view carries in its state. */
const MARK = 'swrFieldView';

// One session at a time, shared by the instances of the view that follow one another (the mode switch swaps the
// instance): the history entry and the full screen are left only when no instance is left, one microtask later.
let users = 0;
let entry: string | null = null;
let counter = 0;
let fullscreen = false;

const isRecord = (value: unknown): value is Record<string, unknown> => typeof value === 'object' && value !== null;
/** The element in full screen; a browser without the Fullscreen API (iPhone Safari) has none, and the property is missing. */
const fullscreenNow = (): Element | null => (document as Partial<Document>).fullscreenElement ?? null;
const markOf = (): unknown => (isRecord(window.history.state) ? window.history.state[MARK] : undefined);

/**
 * The browser side of the full-screen field view (tasks 334 and 335): the Fullscreen API where the browser has it (the
 * view is a fixed `100dvh` layer either way), and one history entry so that the back gesture of the phone leaves the
 * view and not the page. `onLeave` is called when the person leaves by the back gesture or by the browser's own way out
 * of full screen; the X button of the view calls it directly.
 */
export function useFieldSession(onLeave: () => void): void {
  const leave = useRef(onLeave);
  useEffect(() => {
    leave.current = onLeave;
  }, [onLeave]);

  useEffect(() => {
    users += 1;
    if (entry === null) {
      counter += 1;
      entry = `field-view-${String(counter)}`;
      const state: unknown = window.history.state;
      window.history.pushState({ ...(isRecord(state) ? state : {}), [MARK]: entry }, '');
    }
    const token = entry;
    const root = document.documentElement;
    if (fullscreenNow() === null && typeof root.requestFullscreen === 'function') {
      root.requestFullscreen().catch(() => undefined);
    }
    const onPop = () => {
      if (markOf() !== token) {
        entry = null;
        leave.current();
      }
    };
    const onFullscreen = () => {
      if (fullscreenNow() !== null) {
        fullscreen = true;
      } else if (fullscreen) {
        fullscreen = false;
        leave.current();
      }
    };
    window.addEventListener('popstate', onPop);
    document.addEventListener('fullscreenchange', onFullscreen);
    return () => {
      window.removeEventListener('popstate', onPop);
      document.removeEventListener('fullscreenchange', onFullscreen);
      users -= 1;
      queueMicrotask(() => {
        if (users > 0) return;
        if (entry === token) {
          entry = null;
          if (markOf() === token) window.history.back();
        }
        if (fullscreenNow() !== null && typeof document.exitFullscreen === 'function') {
          fullscreen = false;
          document.exitFullscreen().catch(() => undefined);
        }
      });
    };
  }, []);
}
