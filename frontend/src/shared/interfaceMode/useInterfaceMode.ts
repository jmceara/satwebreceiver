// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useContext, useMemo, useState } from 'react';

import { InterfaceModeContext, type InterfaceModeValue } from './context';
import { readInterfaceMode, storeInterfaceMode, type InterfaceMode } from './interfaceMode';

/** The state behind the mode: read from the browser once, stored on every change. */
export function useModeState(initialMode?: InterfaceMode): InterfaceModeValue {
  const [mode, setState] = useState<InterfaceMode>(() => initialMode ?? readInterfaceMode());
  const setMode = useCallback((next: InterfaceMode) => {
    setState(next);
    storeInterfaceMode(next);
  }, []);
  return useMemo(() => ({ mode, setMode }), [mode, setMode]);
}

/**
 * The current interface mode and the way to change it. Outside the provider (a component rendered
 * alone in a test) the hook keeps its own state, read from the browser like the provider does.
 */
export function useInterfaceMode(): InterfaceModeValue {
  const shared = useContext(InterfaceModeContext);
  const own = useModeState();
  return shared ?? own;
}
