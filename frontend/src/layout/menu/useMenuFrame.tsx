// SPDX-License-Identifier: GPL-3.0-or-later

import { Menu, Search } from 'lucide-react';
import { lazy, Suspense, useEffect, useRef } from 'react';

import { Icon } from '../../components/Icon';
import { useI18n } from '../../i18n/useI18n';
import { Breadcrumb } from '../Breadcrumb';
import { ConnectionIndicator } from '../ConnectionIndicator';
import type { Crumb } from '../pageMeta';
import type { ShellFrame } from '../Shell';
import { ThemeButton } from '../ThemeButton';
import { IconRail } from './IconRail';
import { trapTab } from './MenuDialog';
import type { MenuState } from './menuContext';
import { menuCrumbs } from './menuCrumbs';
import { ModeSwitch } from './ModeSwitch';
import { NoticesButton } from './NoticesButton';
import { MoreSheet, PhoneBar } from './PhoneBar';
import { SideMenu } from './SideMenu';

/** The palette is loaded when it is first opened. */
const CommandPalette = lazy(() => import('./CommandPalette'));

/** The whole menu over the page, on a tablet, on a phone and on a computer with the narrow menu. */
function OverMenu({ close }: { readonly close: () => void }) {
  const { t } = useI18n();
  const panel = useRef<HTMLDivElement>(null);
  useEffect(() => {
    document.body.classList.add('drawer-open');
    return () => {
      document.body.classList.remove('drawer-open');
    };
  }, []);
  return (
    <>
      <div className="menu-scrim" aria-hidden="true" onClick={close} />
      <div
        ref={panel}
        className="menu-side menu-side-over"
        role="dialog"
        aria-modal="true"
        aria-label={t('layout.menu')}
        onKeyDown={(event) => {
          if (event.key === 'Escape') {
            event.stopPropagation();
            close();
          } else trapTab(event, panel.current);
        }}
      >
        <SideMenu over />
      </div>
    </>
  );
}

/** What the new menus put around the page for the device: the side menu, the rail or the bar, the top bar and what lies over the page. */
export function useMenuFrame(menu: MenuState, crumbs: readonly Crumb[], active: boolean): ShellFrame | undefined {
  const { t } = useI18n();
  const { device, narrow, overlay, open, close, variant } = menu;
  const phone = device === 'phone';

  // Ctrl+K (Cmd+K) opens the search from anywhere, and closes it.
  const latest = useRef({ open, close, overlay });
  useEffect(() => {
    latest.current = { open, close, overlay };
  });
  useEffect(() => {
    if (!active) return undefined;
    const onKey = (event: KeyboardEvent) => {
      if (!(event.ctrlKey || event.metaKey) || event.altKey || event.shiftKey || event.key.toLowerCase() !== 'k') return;
      const { open: show, close: hide, overlay: shown } = latest.current;
      // A dialog of the page holds an edit: the search does not open over it.
      if (shown === null && document.querySelector('[aria-modal="true"]') !== null) return;
      event.preventDefault();
      if (shown === 'palette') hide();
      else show('palette');
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
    };
  }, [active]);

  if (!active) return undefined;
  const over = overlay === 'menu';
  const inTop = variant.sections.search === 'top';
  return {
    className: `menu-shell menu-${phone ? 'phone' : narrow ? 'narrow' : 'wide'} menu-${device}`,
    inert: over,
    side: phone ? null : narrow ? (
      <IconRail inert={over} />
    ) : (
      <aside className="menu-side" aria-label={t('layout.menu')}>
        <SideMenu over={false} />
      </aside>
    ),
    overlay: (
      <>
        {over && <OverMenu close={close} />}
        {overlay === 'more' && <MoreSheet />}
        {overlay === 'palette' && (
          <Suspense fallback={null}>
            <CommandPalette />
          </Suspense>
        )}
      </>
    ),
    topBar: (
      <header className="topbar">
        {phone && (
          <button
            type="button"
            className="topbar-button"
            aria-label={t('layout.openMenu')}
            title={t('layout.openMenu')}
            onClick={() => {
              open('menu');
            }}
          >
            <Icon icon={Menu} />
          </button>
        )}
        <Breadcrumb crumbs={menuCrumbs(crumbs, variant, phone)} />
        <div className="topbar-end">
          {!phone && variant.sections.mode === 'top' && <ModeSwitch />}
          <ConnectionIndicator />
          {(narrow || phone || inTop) && (
            <button
              type="button"
              className="topbar-button"
              aria-label={t('menu.search')}
              title={t('menu.search')}
              aria-haspopup="dialog"
              onClick={() => {
                open('palette');
              }}
            >
              <Icon icon={Search} />
            </button>
          )}
          <NoticesButton />
          {!phone && <ThemeButton />}
        </div>
      </header>
    ),
    bottom: phone ? <PhoneBar inert={over} /> : null,
  };
}
