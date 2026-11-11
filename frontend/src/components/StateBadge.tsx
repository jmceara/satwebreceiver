// SPDX-License-Identifier: GPL-3.0-or-later

import { LoaderCircle } from 'lucide-react';

import type { StandardStateName } from '../api/types';
import { Badge, type Tone } from './Badge';
import { cx } from './cx';
import { Icon } from './Icon';

/** The one presentation of each standard state (docs/frontend/navigation.md#standard-states). */
const TONES: Record<StandardStateName, Tone | undefined> = {
  Available: 'info',
  Running: 'success',
  Stopped: undefined,
  Initializing: 'attention',
  Warning: 'attention',
  Error: 'error',
  'Not Implemented': undefined,
  Unsupported: undefined,
};

type StateBadgeProps =
  | {
      readonly state: Exclude<StandardStateName, 'Warning' | 'Error'>;
      readonly reason?: undefined;
    }
  | {
      readonly state: 'Warning' | 'Error';
      /** Translated reason; required: a warning or an error without a reason is not shown. */
      readonly reason: string;
    };

/**
 * Badge of a standard state. The text is always the exact state name (never translated or
 * abbreviated), so the state is understood without color; `Initializing` adds an activity icon and
 * `Warning` and `Error` show their reason.
 */
export function StateBadge({ state, reason }: StateBadgeProps) {
  return (
    <span className="state-badge">
      <Badge tone={TONES[state]} className={cx(state === 'Not Implemented' && 'dashed')}>
        {state === 'Initializing' && <Icon icon={LoaderCircle} />}
        {state}
      </Badge>
      {reason !== undefined && <span className="state-reason">{reason}</span>}
    </span>
  );
}
