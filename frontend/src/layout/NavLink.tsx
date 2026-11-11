// SPDX-License-Identifier: GPL-3.0-or-later

import { NavLink as RouterLink } from 'react-router';

import { Icon } from '../components/Icon';
import { useI18n } from '../i18n/useI18n';
import type { Accent, ModuleEntry } from '../app/modules';

interface NavLinkProps {
  readonly module: ModuleEntry;
  readonly accent: Accent;
  /** Icons only: the name stays in the DOM for assistive technology and is the tooltip. */
  readonly collapsed: boolean;
}

/** Menu item: the icon takes the color of the group, the text stays neutral. */
export function NavLink({ module, accent, collapsed }: NavLinkProps) {
  const { t } = useI18n();
  const label = t(module.labelKey);
  return (
    <RouterLink
      to={module.path}
      end={module.path === '/'}
      className="nav-link"
      title={collapsed ? label : undefined}
    >
      <span className={`nav-icon accent-${accent}`}>
        <Icon icon={module.icon} />
      </span>
      <span className="nav-label">{label}</span>
    </RouterLink>
  );
}
