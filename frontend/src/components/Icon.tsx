// SPDX-License-Identifier: GPL-3.0-or-later

import type { LucideIcon } from 'lucide-react';

interface IconProps {
  readonly icon: LucideIcon;
  /** Accessible name, already translated. Omit for a decorative icon (next to visible text). */
  readonly label?: string | undefined;
}

/** Stroke icon on a 24x24 grid, drawn with `currentColor`. Only the imported icons are bundled. */
export function Icon({ icon: Glyph, label }: IconProps) {
  return label === undefined ? (
    <Glyph className="icon" aria-hidden="true" focusable="false" />
  ) : (
    <Glyph className="icon" role="img" aria-label={label} />
  );
}
