// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef } from 'react';
import { Outlet, useLocation } from 'react-router';

import { useI18n } from '../i18n/useI18n';
import { usePageMeta } from '../layout/pageMeta';
import { Shell } from '../layout/Shell';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';

/** Layout route: wraps every page in the shell, sets the document title and moves focus on navigation. */
export function AppLayout() {
  const { t } = useI18n();
  const meta = usePageMeta();
  const { pathname } = useLocation();
  const mainRef = useRef<HTMLElement>(null);
  const firstRender = useRef(true);

  const title = meta === undefined ? PRODUCT_NAME : `${t(meta.titleKey)} · ${PRODUCT_NAME}`;
  useEffect(() => {
    document.title = title;
  }, [title]);

  // After navigation, focus moves to the main region so keyboard and screen reader users start at the page.
  useEffect(() => {
    if (firstRender.current) {
      firstRender.current = false;
      return;
    }
    mainRef.current?.focus();
  }, [pathname]);

  return (
    <Shell crumbs={meta?.crumbs ?? []} mainRef={mainRef}>
      <Outlet />
    </Shell>
  );
}
