// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import type { Tone } from './Badge';
import { cx } from './cx';

interface StatTileProps {
  /** Already translated; shown in small uppercase. */
  readonly label: string;
  /** The role color of the stripe. */
  readonly tone?: Tone | undefined;
  /** Smaller value text, for values that are words (a model name) rather than numbers. */
  readonly compact?: boolean | undefined;
  /** The value: usually a `Value` or a `StateBadge`. */
  readonly children: ReactNode;
}

/**
 * Tile of the dashboard: small uppercase label, value in the mono font and a stripe in the role
 * color. Use inside a `.stats` grid (`StatGrid`). It states what it shows; the value component
 * decides how a missing value looks.
 */
export function StatTile({ label, tone = 'info', compact, children }: StatTileProps) {
  return (
    <div className={cx('stat', tone)}>
      <span className="stat-label">{label}</span>
      <div className={cx('stat-value', compact === true && 'compact')}>{children}</div>
    </div>
  );
}

/** Responsive grid of tiles: four columns, two below 1040 px, one below 640 px. */
export function StatGrid({ children }: { readonly children: ReactNode }) {
  return <div className="stats">{children}</div>;
}
