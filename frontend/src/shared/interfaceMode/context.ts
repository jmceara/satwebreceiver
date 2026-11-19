// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext } from 'react';

import type { InterfaceMode } from './interfaceMode';

export interface InterfaceModeValue {
  readonly mode: InterfaceMode;
  /** Changes the mode everywhere at once and keeps the choice in the browser. */
  readonly setMode: (mode: InterfaceMode) => void;
}

/** `null` outside `InterfaceModeProvider`. */
export const InterfaceModeContext = createContext<InterfaceModeValue | null>(null);
