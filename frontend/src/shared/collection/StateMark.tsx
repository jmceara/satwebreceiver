// SPDX-License-Identifier: GPL-3.0-or-later

import {
  Ban,
  CircleCheck,
  CircleDashed,
  CircleDot,
  LoaderCircle,
  OctagonAlert,
  Square,
  TriangleAlert,
  type LucideIcon,
} from 'lucide-react';

import type { StandardStateName } from '../../api/types';
import { cx } from '../../components/cx';
import { Icon } from '../../components/Icon';
import type { ItemState } from './types';

type MarkTone = 'info' | 'success' | 'neutral' | 'attention' | 'error';

/**
 * Tone and shape of each standard state (docs/frontend/navigation.md#standard-states): the tones of
 * `StateBadge`, and a different shape for each state, so no state is told by colour alone (ADR-038
 * decision 7).
 */
export const STATE_MARKS: Readonly<Record<StandardStateName, { readonly tone: MarkTone; readonly shape: LucideIcon }>> = {
  Available: { tone: 'info', shape: CircleDot },
  Running: { tone: 'success', shape: CircleCheck },
  Stopped: { tone: 'neutral', shape: Square },
  Initializing: { tone: 'attention', shape: LoaderCircle },
  Warning: { tone: 'attention', shape: TriangleAlert },
  Error: { tone: 'error', shape: OctagonAlert },
  'Not Implemented': { tone: 'neutral', shape: CircleDashed },
  Unsupported: { tone: 'neutral', shape: Ban },
};

interface StateMarkProps {
  readonly state: ItemState;
  /** Shows the exact state name next to the mark; otherwise the name is the mark's accessible name. */
  readonly word?: boolean | undefined;
}

/**
 * The state mark of a collection row or item header: a shape in the tone of the state and, when
 * asked, the state word. The state name is never translated.
 */
export function StateMark({ state, word = false }: StateMarkProps) {
  const mark = STATE_MARKS[state.name];
  return (
    <span className={cx('state-mark', mark.tone)} data-state={state.name}>
      <Icon icon={mark.shape} label={word ? undefined : state.name} />
      {word && <span className="state-mark-word">{state.name}</span>}
      {word && state.reason !== undefined && state.reason !== '' && (
        <span className="state-mark-reason">{state.reason}</span>
      )}
    </span>
  );
}
