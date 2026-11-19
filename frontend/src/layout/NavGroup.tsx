// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronRight } from 'lucide-react';
import { useId, useState } from 'react';
import { useLocation } from 'react-router';

import { Icon } from '../components/Icon';
import { cx } from '../components/cx';
import { useI18n } from '../i18n/useI18n';
import type { ModuleEntry, ModuleGroup } from '../app/modules';
import { NavLink } from './NavLink';

interface NavGroupProps {
  readonly group: ModuleGroup;
  readonly entries: readonly ModuleEntry[];
  readonly collapsed: boolean;
}

function containsPath(entries: readonly ModuleEntry[], pathname: string): boolean {
  return entries.some((entry) => (entry.path === '/' ? pathname === '/' : pathname === entry.path));
}

/** Collapsible group (a button with `aria-expanded`). The group of the current page opens by itself. */
export function NavGroup({ group, entries, collapsed }: NavGroupProps) {
  const { t } = useI18n();
  const listId = useId();
  const { pathname } = useLocation();
  const current = containsPath(entries, pathname);
  const [open, setOpen] = useState(current);

  // Reaching a page of the group opens it, and so does the interface mode adding the current page
  // to the group (the Advanced mode turned on from an advanced screen). The open state is not stored.
  const [seen, setSeen] = useState({ pathname, current });
  if (seen.pathname !== pathname || seen.current !== current) {
    setSeen({ pathname, current });
    if (current) setOpen(true);
  }

  const items = entries.map((entry) => <NavLink key={entry.id} module={entry} accent={group.accent} collapsed={collapsed} />);
  if (group.labelKey === null) return <div className="nav-group">{items}</div>;

  // Icons-only menu: every item is in view, so the group headers are not shown.
  const expanded = collapsed || open;
  return (
    <div className="nav-group">
      <button
        type="button"
        className={cx('nav-group-summary', collapsed && 'hidden-in-collapsed')}
        aria-expanded={expanded}
        aria-controls={listId}
        onClick={() => {
          setOpen((value) => !value);
        }}
      >
        <span className={`nav-icon accent-${group.accent}`}>
          <Icon icon={ChevronRight} />
        </span>
        {t(group.labelKey)}
      </button>
      <div id={listId} className="nav-items" hidden={!expanded}>
        {items}
      </div>
    </div>
  );
}
