// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useContext, useMemo, useState } from 'react';

import { DRAWER_QUERY, useMediaQuery } from '../../layout/useMediaQuery';
import { LayoutStyleContext, type LayoutStyleChoiceValue } from './context';
import {
  readLayoutStyleChoice,
  resolveLayoutStyle,
  storeLayoutStyleChoice,
  type LayoutStyle,
  type LayoutStyleChoice,
} from './layoutStyle';

/** The state behind the choice: read from the browser once, stored on every change. */
export function useLayoutStyleState(initialChoice?: LayoutStyleChoice): LayoutStyleChoiceValue {
  const [choice, setState] = useState<LayoutStyleChoice>(() => initialChoice ?? readLayoutStyleChoice());
  const setChoice = useCallback((next: LayoutStyleChoice) => {
    setState(next);
    storeLayoutStyleChoice(next);
  }, []);
  return useMemo(() => ({ choice, setChoice }), [choice, setChoice]);
}

export interface LayoutStyleValue extends LayoutStyleChoiceValue {
  /** The style in use now; follows the window width while the choice is `auto`. */
  readonly style: LayoutStyle;
}

/**
 * The stored choice, the style it resolves to and the way to change it. Outside the provider (a
 * component rendered alone in a test) the hook keeps its own state, read from the browser.
 */
export function useLayoutStyle(): LayoutStyleValue {
  const shared = useContext(LayoutStyleContext);
  const own = useLayoutStyleState();
  const { choice, setChoice } = shared ?? own;
  const narrow = useMediaQuery(DRAWER_QUERY);
  return useMemo(() => ({ choice, setChoice, style: resolveLayoutStyle(choice, narrow) }), [choice, setChoice, narrow]);
}
