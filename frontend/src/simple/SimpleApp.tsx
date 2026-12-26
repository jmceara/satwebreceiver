// SPDX-License-Identifier: GPL-3.0-or-later

import '../styles/components/simple-mode.css';

import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, Navigate, NavLink, Outlet, useLocation } from 'react-router';

import { api, socket } from '../api';
import { useCan } from '../app/permissions';
import { useOptionalSession } from '../app/session';
import { ErrorBoundary } from '../components/ErrorBoundary';
import type { TranslationKey } from '../i18n/catalog';
import { useI18n } from '../i18n/useI18n';
import { useServerLanguage } from '../i18n/useServerLanguage';
import { useServerTimeZone } from '../i18n/useServerTimeZone';
import { RateLimitNotice } from '../layout/RateLimitNotice';
import { APPLICATION_RETENTION } from '../modules/configuration/applicationRetention';
import { useInterfaceMode } from '../shared/interfaceMode';
import { SimpleIcon, SimpleLogo, type SimpleIconName } from './icons';
import { SimpleLayerContext, type SimpleLayer } from './layerContext';
import { lastFullPlace, rememberSimplePlace, SIMPLE_ALIGN, SIMPLE_ANTENNA, SIMPLE_FIRST_PICTURE, SIMPLE_HOME, SIMPLE_PHONE, SIMPLE_SETTINGS, SIMPLE_SETUP } from './place';
import type { SimpleSignal } from './reception';
import { useSaving } from './settings/useSaving';
import { StationContext, useStationState, type SimpleServices } from './useStation';

/** Product name: a proper noun, so it is not part of the translation catalog. */
const PRODUCT_NAME = 'SatWebReceiver';
/** How long the notice after an action stays. */
const NOTICE_MS = 3_200;

const APPLICATION: SimpleServices = { api, socket, retention: APPLICATION_RETENTION };

const SCREENS: readonly { readonly to: string; readonly icon: SimpleIconName; readonly labelKey: TranslationKey }[] = [
  { to: SIMPLE_HOME, icon: 'images', labelKey: 'simpleApp.images' },
  { to: SIMPLE_ANTENNA, icon: 'antenna', labelKey: 'simpleApp.antenna' },
  { to: SIMPLE_SETTINGS, icon: 'settings', labelKey: 'simpleApp.settings' },
];

const SIGNALS: Record<SimpleSignal, { readonly tone: string; readonly icon: SimpleIconName }> = {
  checking: { tone: 'sm-muted', icon: 'waiting' },
  good: { tone: 'sm-ok', icon: 'signalGood' },
  weak: { tone: 'sm-warn', icon: 'signalWeak' },
  none: { tone: 'sm-bad', icon: 'signalNone' },
  unplugged: { tone: 'sm-bad', icon: 'usb' },
  unreachable: { tone: 'sm-bad', icon: 'warning' },
};

function ScreenTabs() {
  const { t } = useI18n();
  return (
    <nav className="sm-tabs" aria-label={t('simpleApp.main')}>
      {SCREENS.map(({ to, icon, labelKey }) => (
        <NavLink key={to} to={to} end>
          <SimpleIcon name={icon} />
          <span>{t(labelKey)}</span>
        </NavLink>
      ))}
    </nav>
  );
}

/** The way out, at hand on every screen; nothing while the station asks nobody to sign in. */
function HeaderSignOut() {
  const { t } = useI18n();
  const session = useOptionalSession();
  // On success the sign-in screen takes the place of this one.
  const leaving = useSaving(() => undefined);
  if (session?.user == null) return null;
  const label = t('simpleApp.account.signOut');
  return (
    <button type="button" className="sm-icon-btn sm-leave" aria-label={label} title={label} disabled={leaving.busy} onClick={() => void leaving.run(session.signOut)}>
      <SimpleIcon name="leave" />
    </button>
  );
}

/**
 * The Simple mode as an application of its own (ADR-046): the name, the signal and three screens. In the Advanced mode these
 * addresses lead to the full interface, where it was left.
 */
export function SimpleApp({ services }: { readonly services?: SimpleServices | undefined }) {
  const { mode } = useInterfaceMode();
  const { pathname } = useLocation();
  // The phone that read the QR code came to point the antenna, whatever mode its browser keeps.
  return mode === 'advanced' && pathname !== SIMPLE_PHONE ? <Navigate to={lastFullPlace()} replace /> : <SimpleFrame services={services ?? APPLICATION} />;
}

function SimpleFrame({ services }: { readonly services: SimpleServices }) {
  const { t } = useI18n();
  useServerLanguage();
  useServerTimeZone();
  const { pathname } = useLocation();
  const station = useStationState(services);
  const main = useRef<HTMLElement>(null);
  const [host, setHost] = useState<HTMLElement | null>(null);
  const [covered, setCovered] = useState(false);
  const [notice, setNotice] = useState<{ readonly text: string; readonly id: number } | null>(null);
  const firstPath = useRef<string | null>(pathname);

  const say = useCallback((text: string) => {
    setNotice((previous) => ({ text, id: (previous?.id ?? 0) + 1 }));
  }, []);
  useEffect(() => {
    if (notice === null) return undefined;
    const timer = setTimeout(() => {
      setNotice(null);
    }, NOTICE_MS);
    return () => {
      clearTimeout(timer);
    };
  }, [notice]);
  const base = useRef<HTMLDivElement>(null);
  const opener = useRef<HTMLElement | null>(null);
  const layer = useMemo<SimpleLayer>(
    () => ({
      host,
      say,
      cover: (from) => {
        // A question that replaces another one keeps the control of the page that opened the first.
        if (base.current?.contains(from) === true) opener.current = from;
        setCovered(true);
      },
      uncover: () => {
        setCovered(false);
      },
    }),
    [host, say],
  );
  // The control that opened the question takes the focus back once the page is no longer inert.
  useEffect(() => {
    if (covered) return;
    if (document.activeElement === document.body) opener.current?.focus({ preventScroll: true });
    opener.current = null;
  }, [covered]);

  const asking = pathname === SIMPLE_SETUP || pathname === SIMPLE_ALIGN || pathname === SIMPLE_PHONE || pathname === SIMPLE_FIRST_PICTURE;
  // A station that receives nothing yet starts with its questions, for whoever can answer them.
  const canChange = useCan('config.change');
  const unanswered = pathname === SIMPLE_HOME && canChange && station.pipelines.status === 'ready' && station.reception === null;

  const title = pathname === SIMPLE_SETUP || pathname === SIMPLE_FIRST_PICTURE ? t('simpleApp.setup.title') : asking ? t('simpleApp.align.name') : t(SCREENS.find((screen) => screen.to === pathname)?.labelKey ?? 'simpleApp.images');
  useEffect(() => {
    document.title = `${title} · ${PRODUCT_NAME}`;
  }, [title]);
  useEffect(() => {
    // The phone page belongs to one visit to the antenna: it is not a place to return to.
    if (pathname !== SIMPLE_PHONE) rememberSimplePlace(pathname);
    // Another screen starts at its top and at its title, for the keyboard and for a screen reader.
    if (firstPath.current === pathname) return;
    firstPath.current = null;
    if (main.current === null) return;
    main.current.scrollTop = 0;
    (main.current.querySelector<HTMLElement>('h1') ?? main.current).focus({ preventScroll: true });
  }, [pathname]);

  const look = SIGNALS[station.signal];
  return (
    <StationContext.Provider value={station}>
      <SimpleLayerContext.Provider value={layer}>
        <div className="sm-app" ref={setHost}>
          {asking ? (
            <div className="sm-base" ref={base} inert={covered}>
              <RateLimitNotice />
              <ErrorBoundary resetKey={pathname}>
                <Outlet />
              </ErrorBoundary>
            </div>
          ) : (
            <div className="sm-base" ref={base} inert={covered}>
              <header className="sm-hd" data-signal={station.signal}>
                <div className="sm-brand">
                  <SimpleLogo />
                  <span>{PRODUCT_NAME}</span>
                </div>
                <ScreenTabs />
                <div className="sm-hd-end">
                {pathname === SIMPLE_ANTENNA ? (
                  <span />
                ) : (
                  <Link className="sm-sig" to={SIMPLE_ANTENNA}>
                    <span className={`sm-sig-mark ${look.tone}`}>
                      <SimpleIcon name={look.icon} />
                    </span>
                    <span>{t(`simpleApp.signal.${station.signal}`)}</span>
                  </Link>
                )}
                  <HeaderSignOut />
                </div>
              </header>
              <main id="main-content" className="sm-scroll" tabIndex={-1} ref={main}>
                <RateLimitNotice />
                <ErrorBoundary resetKey={pathname}>
                  {unanswered ? <Navigate to={SIMPLE_SETUP} replace /> : <Outlet />}
                </ErrorBoundary>
              </main>
              <ScreenTabs />
            </div>
          )}
          <div role="status" aria-live="polite">
            {notice !== null && (
              <div key={notice.id} className="sm-toast">
                {notice.text}
              </div>
            )}
          </div>
        </div>
      </SimpleLayerContext.Provider>
    </StationContext.Provider>
  );
}
