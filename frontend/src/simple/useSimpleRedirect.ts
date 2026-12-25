// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { useInterfaceMode } from '../shared/interfaceMode';
import { lastSimplePlace, rememberFullPlace, SIMPLE_HOME, simpleScreensInUse } from './place';

/**
 * The gate of the full interface (ADR-046, decision 2): with the new Simple mode in use, its home replaces the dashboard,
 * and changing the mode to Simple opens the screen it was left at. Any other address of the full interface opens
 * its own screen. Returns the address to go to, or `null` to show the page.
 */
export function useSimpleRedirect(): string | null {
  const { mode } = useInterfaceMode();
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const previous = useRef(mode);
  const inUse = simpleScreensInUse();
  const target = inUse && mode === 'simple' && pathname === '/' ? SIMPLE_HOME : null;

  useEffect(() => {
    const changed = previous.current !== mode;
    previous.current = mode;
    if (changed && mode === 'simple' && inUse) void navigate(lastSimplePlace());
    else if (target === null) rememberFullPlace(`${pathname}${search}`);
  }, [mode, inUse, navigate, pathname, search, target]);

  return target;
}
