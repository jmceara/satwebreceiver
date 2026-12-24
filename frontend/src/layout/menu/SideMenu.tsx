// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronRight, Search } from 'lucide-react';
import { useEffect, useId, useRef, type ReactNode } from 'react';
import { Link, useLocation } from 'react-router';

import { Icon } from '../../components/Icon';
import { PinIcon, SideMenuIcon } from '../../components/stationIcons';
import { cx } from '../../components/cx';
import { useI18n } from '../../i18n/useI18n';
import { AccountButton } from './AccountButton';
import { useMenu, useWaitingAlerts } from './menuContext';
import { ModeSwitch } from './ModeSwitch';
import type { MenuItem } from './variants';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

function Item({ item, over }: { readonly item: MenuItem; readonly over: boolean }) {
  const { t } = useI18n();
  const { current, ownPins, pins, togglePin, close } = useMenu();
  const { pathname } = useLocation();
  const waiting = useWaitingAlerts();
  const label = t(item.labelKey);
  const pinned = ownPins?.includes(item.id) ?? pins.some((pin) => pin.id === item.id);
  const count = item.id === 'alerts' ? (waiting?.count ?? 0) : 0;
  return (
    <div className={cx('menu-item', current === item.id && 'current')}>
      <Link
        to={item.path}
        replace={over}
        aria-current={current === item.id ? 'page' : undefined}
        onClick={(event) => {
          // The page is already open: nothing to load, the menu over it goes away.
          if (over && item.path === pathname) {
            event.preventDefault();
            close();
          }
        }}
      >
        <span className={`nav-icon accent-${item.accent}`}>
<Icon icon={item.icon} />
</span>
        <span className="menu-item-label">{label}</span>
        {count > 0 && (
          <b className="menu-count">
            {count}
            <span className="visually-hidden"> {t('menu.waiting')}</span>
          </b>
        )}
      </Link>
      {item.id !== 'dashboard' && (
        <button
          type="button"
          className="menu-pin"
          aria-pressed={pinned}
          aria-label={t('menu.pin', { name: label })}
          title={t(pinned ? 'menu.unpinHint' : 'menu.pinHint')}
          onClick={() => {
            togglePin(item);
          }}
        >
          <Icon icon={PinIcon} />
        </button>
      )}
    </div>
  );
}

function Section({ id, title, count, children }: { readonly id: string; readonly title: string; readonly count: number; readonly children: ReactNode }) {
  const { isOpen, toggleSection } = useMenu();
  const listId = useId();
  const open = isOpen(id);
  return (
    <div className="menu-section">
      <button
        type="button"
        data-section={id}
        aria-expanded={open}
        aria-controls={listId}
        onClick={() => {
          toggleSection(id);
        }}
      >
        <Icon icon={ChevronRight} />
        {title}
        {!open && <em>{count}</em>}
      </button>
      <div id={listId} hidden={!open}>
        {open && children}
      </div>
    </div>
  );
}

/** The menu of the new variants: search, the pages in groups, pins and recent pages, the interface mode and the account. */
export function SideMenu({ over }: { readonly over: boolean }) {
  const { t } = useI18n();
  const menu = useMenu();
  const { variant, visible, pins, recent, focusSection, narrow, device } = menu;
  const root = useRef<HTMLDivElement>(null);
  const top = visible.filter((item) => item.group === null);

  useEffect(() => {
    if (!over) return;
    const target =
      (focusSection === null ? null : root.current?.querySelector<HTMLElement>(`[data-section="${focusSection}"]`)) ?? root.current?.querySelector<HTMLElement>('.menu-scroll a');
    target?.focus();
    if (focusSection !== null) target?.scrollIntoView({ block: 'start' });
  }, [over, focusSection]);

  const collapseLabel = t(narrow ? 'menu.keepOpen' : 'menu.collapse');
  const list = (items: readonly MenuItem[]) => items.map((item) => <Item key={item.id} item={item} over={over} />);
  return (
    <div className="menu-side-inner" ref={root}>
      <div className="menu-brand">
        <img src="/icons/icon.svg" alt="" width={36} height={36} />
        <div>
          <b>{PRODUCT_NAME}</b>
          <span>{t('layout.subtitle')}</span>
        </div>
        {device === 'pc' && (
          <button type="button" className="topbar-button" aria-label={collapseLabel} title={collapseLabel} onClick={menu.toggleNarrow}>
            <Icon icon={SideMenuIcon} />
          </button>
        )}
      </div>
      {variant.sections.search === 'side' && (
        <button
          type="button"
          className="menu-find"
          aria-haspopup="dialog"
          onClick={() => {
            menu.open('palette');
          }}
        >
          <Icon icon={Search} />
          {t('menu.search')}
          <kbd>{t('menu.searchKeys')}</kbd>
        </button>
      )}
      <nav className="menu-scroll" aria-label={t('layout.menu')}>
        {list(top)}
        {pins.length > 0 && (
          <Section id="pins" title={t('menu.groups.pinned')} count={pins.length}>
            {list(pins)}
          </Section>
        )}
        {variant.groups.map((group) => {
          const items = visible.filter((item) => item.group?.id === group.id);
          return items.length === 0 ? null : (
            <Section key={group.id} id={group.id} title={t(group.labelKey)} count={items.length}>
              {list(items)}
            </Section>
          );
        })}
        {variant.sections.recent && recent.length > 0 && (
          <Section id="recent" title={t('menu.groups.recent')} count={recent.length}>
            {list(recent)}
          </Section>
        )}
      </nav>
      <div className="menu-foot">
        {variant.sections.mode === 'side' && <ModeSwitch hint />}
        <AccountButton />
      </div>
    </div>
  );
}
