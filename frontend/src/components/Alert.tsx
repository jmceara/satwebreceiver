// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleCheck, Info, OctagonAlert, TriangleAlert, type LucideIcon } from 'lucide-react';
import type { ReactNode } from 'react';

import { Icon } from './Icon';

type AlertTone = 'info' | 'success' | 'attention' | 'error';

const ICONS: Record<AlertTone, LucideIcon> = {
  info: Info,
  success: CircleCheck,
  attention: TriangleAlert,
  error: OctagonAlert,
};

interface AlertProps {
  readonly tone?: AlertTone | undefined;
  readonly title?: string | undefined;
  readonly children: ReactNode;
}

/** Inline notice for a persistent condition of the screen. The icon repeats the role. */
export function Alert({ tone = 'info', title, children }: AlertProps) {
  return (
    <div className={`alert ${tone}`} role={tone === 'error' ? 'alert' : 'status'}>
      <Icon icon={ICONS[tone]} />
      <div className="alert-body">
        {title !== undefined && <strong className="alert-title">{title}</strong>}
        <div>{children}</div>
      </div>
    </div>
  );
}
