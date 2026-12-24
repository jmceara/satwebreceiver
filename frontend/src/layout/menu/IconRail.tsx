// SPDX-License-Identifier: GPL-3.0-or-later

import { Menu, Search } from 'lucide-react';
import { Link } from 'react-router';

import { Icon } from '../../components/Icon';
import { cx } from '../../components/cx';
import { useI18n } from '../../i18n/useI18n';
import { useMenu } from './menuContext';

/** The narrow menu of a tablet, and of a computer whose menu was collapsed: a group opens the whole menu over the page. */
export function IconRail({ inert }: { readonly inert: boolean }) {
  const { t } = useI18n();
  const { variant, visible, current, open } = useMenu();
  const groupOfPage = visible.find((item) => item.id === current)?.group?.id;
  return (
    <nav className="menu-rail" aria-label={t('menu.iconMenu')} inert={inert}>
      <button
        type="button"
        className="menu-rail-button"
        aria-label={t('menu.expand')}
        title={t('menu.expand')}
        onClick={() => {
          open('menu');
        }}
      >
        <Icon icon={Menu} />
        {t('menu.menu')}
      </button>
      {visible
        .filter((item) => item.group === null)
        .map((item) => (
          <Link key={item.id} to={item.path} className={cx('menu-rail-button', current === item.id && 'current')} aria-current={current === item.id ? 'page' : undefined}>
            <span className={`nav-icon accent-${item.accent}`}>
<Icon icon={item.icon} />
</span>
            {t(item.labelKey)}
          </Link>
        ))}
      {variant.groups
        .filter((group) => visible.some((item) => item.group?.id === group.id))
        .map((group) => (
          <button
            key={group.id}
            type="button"
            className={cx('menu-rail-button', groupOfPage === group.id && 'current')}
            aria-label={t('menu.openGroup', { group: t(group.labelKey) })}
            title={t('menu.openGroup', { group: t(group.labelKey) })}
            onClick={() => {
              open('menu', group.id);
            }}
          >
            <span className={`nav-icon accent-${group.accent}`}>
<Icon icon={group.icon} />
</span>
            {t(group.labelKey)}
          </button>
        ))}
      <button
        type="button"
        className="menu-rail-button menu-rail-search"
        aria-label={t('menu.search')}
        aria-haspopup="dialog"
        onClick={() => {
          open('palette');
        }}
      >
        <Icon icon={Search} />
        {t('menu.searchShort')}
      </button>
    </nav>
  );
}
