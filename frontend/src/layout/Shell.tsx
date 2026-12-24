// SPDX-License-Identifier: GPL-3.0-or-later

import { X } from 'lucide-react';
import { useEffect, useId, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';
import { useLocation } from 'react-router';

import { Icon } from '../components/Icon';
import { cx } from '../components/cx';
import { useI18n } from '../i18n/useI18n';
import type { Crumb } from './pageMeta';
import { TopBar } from './TopBar';
import { DRAWER_QUERY, useMediaQuery } from './useMediaQuery';

const FOCUSABLE = 'a[href], button:not([disabled]), input:not([disabled]), select:not([disabled]), textarea:not([disabled]), [tabindex]:not([tabindex="-1"])';

/** What a menu of the new variants puts around the page in place of the classic menu area, top bar and drawer (tasks 415 and 416). */
export interface ShellFrame {
  readonly className: string;
  readonly side: ReactNode;
  readonly overlay: ReactNode;
  readonly topBar: ReactNode;
  readonly bottom: ReactNode;
  /** The page behind an open menu does not take focus or clicks. */
  readonly inert: boolean;
}

interface ShellProps {
  readonly frame?: ShellFrame | undefined;
  readonly crumbs: readonly Crumb[];
  /** Content of the menu area; delivered by the menu task. May be empty. */
  readonly menu?: ReactNode;
  /** Narrow (icons only) menu on desktop. The control and the remembered choice belong to the menu. */
  readonly menuCollapsed?: boolean | undefined;
  /** Area on the right of the top bar. */
  readonly topBarEnd?: ReactNode;
  /** Receives the main region, to move focus there after navigation. */
  readonly mainRef?: React.RefObject<HTMLElement | null>;
  readonly children: ReactNode;
}

/**
 * Application shell: menu area on the left, top bar and content on the right. Below 880 px the menu
 * area is a drawer, a modal surface that closes with its control, the overlay, Esc and navigation.
 */
export function Shell({ crumbs, menu, menuCollapsed, topBarEnd, mainRef, frame, children }: ShellProps) {
  const { t } = useI18n();
  const menuId = useId();
  const location = useLocation();
  const narrow = useMediaQuery(DRAWER_QUERY);
  const [requestedOpen, setRequestedOpen] = useState(false);
  const drawerRef = useRef<HTMLDivElement>(null);
  const buttonFocusTarget = useRef<HTMLElement | null>(null);
  const open = frame === undefined && narrow && requestedOpen;

  // Navigation, or leaving the narrow layout, closes the drawer. The state is not stored. Adjusted
  // while rendering (React's pattern for state that follows other state) instead of in an effect.
  const [seen, setSeen] = useState({ narrow, path: location.pathname });
  if (seen.narrow !== narrow || seen.path !== location.pathname) {
    setSeen({ narrow, path: location.pathname });
    setRequestedOpen(false);
  }

  useEffect(() => {
    if (!open) return;
    buttonFocusTarget.current = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    document.body.classList.add('drawer-open');
    const drawer = drawerRef.current;
    (drawer?.querySelector<HTMLElement>(FOCUSABLE) ?? drawer)?.focus();
    return () => {
      document.body.classList.remove('drawer-open');
      const trigger = buttonFocusTarget.current;
      if (trigger !== null && document.contains(trigger)) trigger.focus();
    };
  }, [open]);

  function onKeyDown(event: KeyboardEvent<HTMLDivElement>) {
    if (!open) return;
    if (event.key === 'Escape') {
      event.stopPropagation();
      setRequestedOpen(false);
      return;
    }
    if (event.key !== 'Tab' || drawerRef.current === null) return;
    const focusable = [...drawerRef.current.querySelectorAll<HTMLElement>(FOCUSABLE)];
    const first = focusable[0];
    const last = focusable[focusable.length - 1];
    if (first === undefined || last === undefined) {
      event.preventDefault();
      return;
    }
    const active = document.activeElement;
    if (event.shiftKey && (active === first || active === drawerRef.current)) {
      event.preventDefault();
      last.focus();
    } else if (!event.shiftKey && active === last) {
      event.preventDefault();
      first.focus();
    }
  }

  return (
    <div className={cx('app-shell', frame === undefined ? menuCollapsed === true && 'menu-collapsed' : frame.className)} onKeyDown={onKeyDown}>
      <a
        className="skip-link"
        href="#main-content"
        onClick={(event) => {
          event.preventDefault();
          mainRef?.current?.focus();
        }}
      >
        {t('layout.skipToContent')}
      </a>
      {/* The page keeps its place in the tree whatever the menu is, so a change of the menu does not start it again. */}
      {frame === undefined ? (
        <div
          id={menuId}
          ref={drawerRef}
          className={cx('app-menu', open && 'open')}
          {...(open ? { role: 'dialog', 'aria-modal': true, 'aria-label': t('layout.menu'), tabIndex: -1 } : {})}
        >
          {open && (
            <button
              type="button"
              className="icon-button drawer-close"
              aria-label={t('layout.closeMenu')}
              title={t('layout.closeMenu')}
              onClick={() => {
                setRequestedOpen(false);
              }}
            >
              <Icon icon={X} />
            </button>
          )}
          <nav aria-label={t('layout.menu')}>{menu}</nav>
        </div>
      ) : (
        frame.side
      )}
      {frame === undefined ? open && (
        <div
          className="app-overlay show"
          aria-hidden="true"
          onClick={() => {
            setRequestedOpen(false);
          }}
        />
      ) : (
        frame.overlay
      )}
      <div className="app-main" inert={frame?.inert ?? open}>
        {frame === undefined ? (
          <TopBar
            crumbs={crumbs}
            menuId={menuId}
            menuOpen={open}
            end={topBarEnd}
            onMenuButton={() => {
              setRequestedOpen(true);
            }}
          />
        ) : (
          frame.topBar
        )}
        <main id="main-content" className="app-content" tabIndex={-1} ref={mainRef}>
          {children}
        </main>
      </div>
      {frame?.bottom}
    </div>
  );
}
