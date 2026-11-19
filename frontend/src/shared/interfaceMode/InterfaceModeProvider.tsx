// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { InterfaceModeContext } from './context';
import type { InterfaceMode } from './interfaceMode';
import { useModeState } from './useInterfaceMode';

/** Holds the interface mode for the whole application; read once from the browser on mount. */
export function InterfaceModeProvider({
  children,
  initialMode,
}: {
  readonly children: ReactNode;
  /** Tests start in a given mode without reading the browser storage. */
  readonly initialMode?: InterfaceMode | undefined;
}) {
  const value = useModeState(initialMode);
  return <InterfaceModeContext.Provider value={value}>{children}</InterfaceModeContext.Provider>;
}
