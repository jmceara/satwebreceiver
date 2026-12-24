// SPDX-License-Identifier: GPL-3.0-or-later

import { Ellipsis, Menu, Moon, Search, Sun, X } from 'lucide-react';
import { Link, useLocation } from 'react-router';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { cx } from '../../components/cx';
import { useI18n } from '../../i18n/useI18n';
import type { ModuleId } from '../../shared/interfaceMode/registry';
import { useThemeSwitch } from '../useThemeSwitch';
import { MenuDialog } from './MenuDialog';
import { useMenu, type MenuState } from './menuContext';
import { ModeSwitch } from './ModeSwitch';
import { barItems, barLabelKey, type MenuItem } from './variants';

const TILES = 8;
/** Pages offered on the sheet after the pins, the alerts and the recent ones. */
const USUAL: readonly ModuleId[] = ['configuration', 'image-animation', 'administration', 'product-catalog'];

function tilesOf({ variant, visible, items, pins, ownPins, recent }: MenuState): readonly MenuItem[] {
  const bar = barItems(variant, visible, ownPins);
  const wanted = [...pins, ...items.filter((item) => item.id === 'alerts'), ...recent, ...USUAL.flatMap((id) => items.filter((item) => item.id === id))];
  return [...new Set(wanted)].filter((item) => visible.includes(item) && !bar.includes(item)).slice(0, TILES);
}

/** The bar at the bottom of the phone: the dashboard, three pages and *More*. */
export function PhoneBar({ inert }: { readonly inert: boolean }) {
  const { t } = useI18n();
  const { variant, visible, ownPins, current, open } = useMenu();
  const items = barItems(variant, visible, ownPins);
  return (
    <nav className="menu-tabs" aria-label={t('menu.quickMenu')} inert={inert}>
      {items.map((item) => (
        <Link key={item.id} to={item.path} aria-current={current === item.id ? 'page' : undefined}>
          <Icon icon={item.icon} />
          {t(barLabelKey(item))}
        </Link>
      ))}
      <button
        type="button"
        aria-haspopup="dialog"
        className={cx(!items.some((item) => item.id === current) && 'current')}
        onClick={() => {
          open('more');
        }}
      >
        <Icon icon={Ellipsis} />
        {t('menu.more')}
      </button>
    </nav>
  );
}

/** The sheet behind *More*: the pages that are not on the bar, the search, the mode, the whole menu and the theme. */
export function MoreSheet() {
  const { t } = useI18n();
  const menu = useMenu();
  const theme = useThemeSwitch();
  const { pathname } = useLocation();
  return (
    <MenuDialog label={t('menu.more')} className="menu-sheet" onClose={menu.close}>
      <div className="menu-sheet-head">
        <h2>{t('menu.more')}</h2>
        <button
          type="button"
          className="topbar-button"
          aria-label={t('menu.search')}
          title={t('menu.search')}
          onClick={() => {
            menu.open('palette');
          }}
        >
          <Icon icon={Search} />
        </button>
        <button type="button" className="topbar-button" aria-label={t('common.close')} title={t('common.close')} data-autofocus onClick={menu.close}>
          <Icon icon={X} />
        </button>
      </div>
      <div className="menu-tiles">
        {tilesOf(menu).map((item) => (
          <Link
            key={item.id}
            to={item.path}
            replace
            onClick={(event) => {
              if (item.path !== pathname) return;
              event.preventDefault();
              menu.close();
            }}
          >
            <span className={`nav-icon accent-${item.accent}`}>
<Icon icon={item.icon} />
</span>
            {t(item.labelKey)}
          </Link>
        ))}
      </div>
      <ModeSwitch />
      <div className="menu-sheet-actions">
        <Button
          onClick={() => {
            menu.open('menu');
          }}
        >
          <Icon icon={Menu} />
          {t('menu.full')}
        </Button>
        <Button onClick={theme.toggle} aria-label={theme.label}>
          <Icon icon={theme.dark ? Sun : Moon} />
          {t(theme.dark ? 'layout.themeLight' : 'layout.themeDark')}
        </Button>
      </div>
    </MenuDialog>
  );
}
