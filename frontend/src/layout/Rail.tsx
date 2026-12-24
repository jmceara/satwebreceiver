// SPDX-License-Identifier: GPL-3.0-or-later

import { PanelLeftClose, PanelLeftOpen } from 'lucide-react';

import { entriesOfGroup, GROUPS, MODULES, visibleModules } from '../app/modules';
import { usePermissions } from '../app/permissions';
import { Icon } from '../components/Icon';
import { useI18n } from '../i18n/useI18n';
import { useInterfaceMode } from '../shared/interfaceMode';
import { NavGroup } from './NavGroup';
import { RailFooter } from './RailFooter';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

interface RailProps {
  /** Icons only (desktop). Always false in the drawer. */
  readonly collapsed: boolean;
  /** The collapse button exists only where the menu sits beside the page. */
  readonly canCollapse: boolean;
  readonly onToggle: () => void;
}

/** Side menu: brand, collapse button, groups built from the registry, and the footer. */
export function Rail({ collapsed, canCollapse, onToggle }: RailProps) {
  const { t } = useI18n();
  const granted = usePermissions();
  const { mode } = useInterfaceMode();
  const visible = visibleModules(MODULES, granted, mode);
  const label = collapsed ? t('layout.expandMenu') : t('layout.collapseMenu');
  return (
    <div className="rail">
      <div className="rail-brand">
        <img className="brand-mark" src="/icons/icon.svg" alt="" width={36} height={36} />
        <span className="brand-text">
          <span className="brand-name">{PRODUCT_NAME}</span>
          <span className="brand-subtitle">{t('layout.subtitle')}</span>
        </span>
        {canCollapse && (
          <button type="button" className="rail-toggle" onClick={onToggle} aria-expanded={!collapsed} aria-label={label} title={label}>
            <Icon icon={collapsed ? PanelLeftOpen : PanelLeftClose} />
          </button>
        )}
      </div>
      <div className="nav-stack">
        {GROUPS.map((group) => {
          const entries = entriesOfGroup(visible, group.id);
          // A group with no visible items disappears.
          return entries.length === 0 ? null : <NavGroup key={group.id} group={group} entries={entries} collapsed={collapsed} />;
        })}
      </div>
      <RailFooter collapsed={collapsed} />
    </div>
  );
}
