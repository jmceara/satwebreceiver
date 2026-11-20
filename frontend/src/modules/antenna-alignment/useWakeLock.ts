// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

/** What the browser gives to keep the screen on: asks the lock; `null` when the browser cannot. */
export type WakeRequest = (() => Promise<{ release: () => Promise<void> }>) | null;

export type WakeState = 'on' | 'unsupported' | 'refused' | 'pending';

/** The screen wake lock of the browser as a request, or `null` when it has none. */
export function browserWakeRequest(): WakeRequest {
  const nav: (Navigator & { wakeLock?: { request: (type: 'screen') => Promise<{ release: () => Promise<void> }> } }) | undefined =
    typeof navigator === 'undefined' ? undefined : navigator;
  const lock = nav?.wakeLock;
  return lock === undefined ? null : () => lock.request('screen');
}

/** Keeps the screen on while the page that uses it is shown and in front. */
export function useWakeLock(request: WakeRequest): WakeState {
  const [state, setState] = useState<WakeState>(request === null ? 'unsupported' : 'pending');
  useEffect(() => {
    if (request === null) return undefined;
    let sentinel: { release: () => Promise<void> } | null = null;
    let active = true;
    const acquire = () => {
      if (typeof document !== 'undefined' && document.visibilityState === 'hidden') return;
      request().then(
        (lock) => {
          if (!active) {
            void lock.release().catch(() => undefined);
            return;
          }
          sentinel = lock;
          setState('on');
        },
        () => {
          if (active) setState('refused');
        },
      );
    };
    // The browser drops the lock when the page is hidden; it is asked again when the page returns.
    const onVisible = () => {
      if (document.visibilityState === 'visible') acquire();
    };
    acquire();
    document.addEventListener('visibilitychange', onVisible);
    return () => {
      active = false;
      document.removeEventListener('visibilitychange', onVisible);
      if (sentinel !== null) void sentinel.release().catch(() => undefined);
    };
  }, [request]);
  return state;
}
