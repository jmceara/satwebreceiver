// SPDX-License-Identifier: GPL-3.0-or-later

import { Menu } from 'lucide-react';
import type { ReactNode } from 'react';

import { Icon } from '../components/Icon';
import { useI18n } from '../i18n/useI18n';
import { Breadcrumb } from './Breadcrumb';
import type { Crumb } from './pageMeta';

interface TopBarProps {
  readonly crumbs: readonly Crumb[];
  /** Id of the menu area that the button opens. */
  readonly menuId: string;
  readonly menuOpen: boolean;
  readonly onMenuButton: () => void;
  /** Area on the right for later tasks (connection status indicator). */
  readonly end?: ReactNode;
}

/** Fixed bar of the content column: menu button (narrow screens only), breadcrumb and a free area. */
export function TopBar({ crumbs, menuId, menuOpen, onMenuButton, end }: TopBarProps) {
  const { t } = useI18n();
  return (
    <header className="topbar">
      <button
        type="button"
        className="menu-button"
        aria-label={t('layout.openMenu')}
        title={t('layout.openMenu')}
        aria-expanded={menuOpen}
        aria-controls={menuId}
        onClick={onMenuButton}
      >
        <Icon icon={Menu} />
      </button>
      <Breadcrumb crumbs={crumbs} />
      {end !== undefined && <div className="topbar-end">{end}</div>}
    </header>
  );
}
