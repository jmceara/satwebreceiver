// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';
import { useLocation, useNavigate } from 'react-router';

import { useInterfaceMode } from '../shared/interfaceMode';
import { lastSimplePlace, rememberFullPlace, SIMPLE_HOME } from './place';

/**
 * The gate of the full interface (ADR-046, decision 2): in the Simple mode its home replaces the dashboard,
 * and changing the mode to Simple opens the screen it was left at. Any other address of the full interface opens
 * its own screen. Returns the address to go to, or `null` to show the page.
 */
export function useSimpleRedirect(): string | null {
  const { mode } = useInterfaceMode();
  const { pathname, search } = useLocation();
  const navigate = useNavigate();
  const previous = useRef(mode);
  const target = mode === 'simple' && pathname === '/' ? SIMPLE_HOME : null;

  useEffect(() => {
    const changed = previous.current !== mode;
    previous.current = mode;
    if (changed && mode === 'simple') void navigate(lastSimplePlace());
    else if (target === null) rememberFullPlace(`${pathname}${search}`);
  }, [mode, navigate, pathname, search, target]);

  return target;
}
