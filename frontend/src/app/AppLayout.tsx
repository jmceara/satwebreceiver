// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';
import { Navigate, Outlet, useLocation } from 'react-router';

import { ErrorBoundary } from '../components/ErrorBoundary';
import { useI18n } from '../i18n/useI18n';
import { useServerLanguage } from '../i18n/useServerLanguage';
import { useServerTimeZone } from '../i18n/useServerTimeZone';
import { AlertIndicator } from '../layout/AlertIndicator';
import { ConnectionIndicator } from '../layout/ConnectionIndicator';
import { AlertWatch } from '../layout/menu/AlertWatch';
import { useMenuFrame } from '../layout/menu/useMenuFrame';
import { MenuContext } from '../layout/menu/menuContext';
import { useMenuState, useMenuVariant } from '../layout/menu/useMenuState';
import { useMenuCollapsed } from '../layout/menuState';
import { usePageMeta } from '../layout/pageMeta';
import { Rail } from '../layout/Rail';
import { RateLimitNotice } from '../layout/RateLimitNotice';
import { SetupBanner } from '../layout/SetupBanner';
import { Shell } from '../layout/Shell';
import { ThemeButton } from '../layout/ThemeButton';
import { DRAWER_QUERY, useMediaQuery } from '../layout/useMediaQuery';
import { useSimpleRedirect } from '../simple/useSimpleRedirect';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

/** Layout route: wraps every page in the shell, sets the document title and moves focus on navigation. */
export function AppLayout() {
  const { t } = useI18n();
  useServerLanguage();
  useServerTimeZone();
  const meta = usePageMeta();
  const { pathname } = useLocation();
  const mainRef = useRef<HTMLElement>(null);
  const firstRender = useRef(true);
  const [collapsedChoice, toggleCollapsed] = useMenuCollapsed();
  const drawer = useMediaQuery(DRAWER_QUERY);
  // The choice applies to the desktop menu only; the drawer is always expanded.
  const collapsed = collapsedChoice && !drawer;

  const variant = useMenuVariant();
  const menu = useMenuState(variant);
  const frame = useMenuFrame(menu, meta?.crumbs ?? [], variant !== 'classic');

  // The Simple mode with its own screens (ADR-046): its home takes the place of the dashboard.
  const simple = useSimpleRedirect();

  const title = meta === undefined ? PRODUCT_NAME : `${t(meta.titleKey)} · ${PRODUCT_NAME}`;
  useEffect(() => {
    document.title = title;
  }, [title]);

  // After navigation, focus moves to the main region so keyboard and screen reader users start at the page,
  // unless the page already placed it: inside a dialog or a part marked `data-manages-focus` (a collection
  // screen moves it to the heading it opened or back to the row it came from). The page's effects run first.
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    const placed = document.activeElement;
    if (placed instanceof Element && placed.closest('[data-manages-focus], [aria-modal="true"]') !== null) return;
    mainRef.current?.focus();
  }, [pathname]);

  if (simple !== null) return <Navigate to={simple} replace />;
  return (
    <MenuContext.Provider value={menu}>
      <AlertWatch active={frame !== undefined}>
        <Shell
          crumbs={meta?.crumbs ?? []}
          mainRef={mainRef}
          frame={frame}
          menuCollapsed={collapsed}
          topBarEnd={
            <>
              <ConnectionIndicator />
              <AlertIndicator />
              <ThemeButton />
            </>
          }
          menu={<Rail collapsed={collapsed} canCollapse={!drawer} onToggle={toggleCollapsed} />}
        >
          <SetupBanner />
          <RateLimitNotice />
          <ErrorBoundary resetKey={pathname}>
            <Outlet />
          </ErrorBoundary>
        </Shell>
      </AlertWatch>
    </MenuContext.Provider>
  );
}
