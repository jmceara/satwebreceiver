// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext } from 'react';

import type { LayoutStyleChoice } from './layoutStyle';

export interface LayoutStyleChoiceValue {
  readonly choice: LayoutStyleChoice;
  /** Changes the choice everywhere at once and keeps it in the browser. */
  readonly setChoice: (choice: LayoutStyleChoice) => void;
}

/** `null` outside `LayoutStyleProvider`. */
export const LayoutStyleContext = createContext<LayoutStyleChoiceValue | null>(null);
