// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

interface PageHeaderProps {
  readonly title: string;
  readonly subtitle?: string | undefined;
  /** Buttons on the right of the title. */
  readonly actions?: ReactNode;
}

/** Title, optional subtitle and actions; the `h1` of every page. */
export function PageHeader({ title, subtitle, actions }: PageHeaderProps) {
  return (
    <div className="page-header">
      <div>
        <h1>{title}</h1>
        {subtitle !== undefined && <p>{subtitle}</p>}
      </div>
      {actions !== undefined && <div className="page-header-actions">{actions}</div>}
    </div>
  );
}
