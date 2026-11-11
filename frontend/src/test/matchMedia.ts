// SPDX-License-Identifier: GPL-3.0-or-later

import { act } from '@testing-library/react';

let narrow = false;
const listeners = new Set<() => void>();

/** Installs a controllable `matchMedia`: every query matches when the screen is set to narrow. */
export function installMatchMedia(initialNarrow = false): void {
  narrow = initialNarrow;
  listeners.clear();
  window.matchMedia = ((query: string) => ({
    media: query,
    get matches() {
      return narrow;
    },
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  })) as unknown as typeof window.matchMedia;
}

export function setNarrow(value: boolean): void {
  narrow = value;
  act(() => {
    listeners.forEach((listener) => {
      listener();
    });
  });
}
