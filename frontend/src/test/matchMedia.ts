// SPDX-License-Identifier: GPL-3.0-or-later

import { act } from '@testing-library/react';

let narrow = false;
/** Width of the simulated screen when it is narrow, in CSS pixels; `null` means every query matches. */
let narrowWidth: number | null = null;
const listeners = new Set<() => void>();

/** Installs a controllable `matchMedia`: every query matches when the screen is set to narrow. */
export function installMatchMedia(initialNarrow = false, width: number | null = null): void {
  narrow = initialNarrow;
  narrowWidth = width;
  listeners.clear();
  window.matchMedia = ((query: string) => ({
    media: query,
    get matches() {
      if (!narrow) return false;
      const max = /max-width:\s*(\d+)px/.exec(query);
      return narrowWidth === null || max?.[1] === undefined ? true : narrowWidth <= Number(max[1]);
    },
    addEventListener: (_: string, listener: () => void) => listeners.add(listener),
    removeEventListener: (_: string, listener: () => void) => listeners.delete(listener),
  })) as unknown as typeof window.matchMedia;
}

/** Narrow screen of `width` pixels: only the `max-width` queries it satisfies match (task 225). */
export function setNarrow(value: boolean, width: number | null = null): void {
  narrow = value;
  narrowWidth = width;
  act(() => {
    listeners.forEach((listener) => {
      listener();
    });
  });
}
