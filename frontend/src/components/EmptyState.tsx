// SPDX-License-Identifier: GPL-3.0-or-later

import type { LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';

import { Icon } from './Icon';

interface EmptyStateProps {
  readonly icon: LucideIcon;
  /** Already translated. */
  readonly title: string;
  /** One sentence that explains why there is nothing to show. */
  readonly children?: ReactNode;
  /** Optional action, for example a button. */
  readonly action?: ReactNode;
  /** Shown above the title, for example the state badge. */
  readonly badge?: ReactNode;
}

/** A list with no items, or a module that does not exist yet. It says what it is and simulates nothing. */
export function EmptyState({ icon, title, children, action, badge }: EmptyStateProps) {
  return (
    <div className="empty-state">
      <Icon icon={icon} />
      {badge}
      <p className="empty-state-title">{title}</p>
      {children !== undefined && <p className="empty-state-text">{children}</p>}
      {action !== undefined && <div className="empty-state-action">{action}</div>}
    </div>
  );
}
