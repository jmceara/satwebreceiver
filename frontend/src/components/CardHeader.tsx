// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

interface CardHeaderProps {
  readonly title: ReactNode;
  readonly subtitle?: ReactNode;
  /** Buttons placed on the right of the title. */
  readonly actions?: ReactNode;
  /** Heading level of the title, following the page outline. */
  readonly level?: 2 | 3 | 4 | undefined;
}

export function CardHeader({ title, subtitle, actions, level = 2 }: CardHeaderProps) {
  const Heading = `h${String(level)}` as 'h2' | 'h3' | 'h4';
  return (
    <header className="card-header">
      <div>
        <Heading className="card-title">{title}</Heading>
        {subtitle !== undefined && <p className="card-subtitle">{subtitle}</p>}
      </div>
      {actions !== undefined && <div className="card-actions">{actions}</div>}
    </header>
  );
}
