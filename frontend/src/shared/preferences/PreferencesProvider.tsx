// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState, type ReactNode } from 'react';

import { api } from '../../api';
import { uiPreferencesClient, type UiPreferencesClient } from '../../api/uiPreferences';
import { useOptionalSession } from '../../app/session';
import { PreferencesContext, useOptionalPreferencesService } from './context';
import { PreferencesService } from './service';

/**
 * Holds the preference service for the whole application. It sits outside the session provider so the
 * sign-in screen already has the theme; `PreferencesSessionBridge`, inside the session, tells it who is
 * signed in.
 */
export function PreferencesProvider({
  children,
  client,
}: {
  readonly children: ReactNode;
  /** Tests pass a simulated client. */
  readonly client?: UiPreferencesClient | undefined;
}) {
  const [service] = useState(() => new PreferencesService({ client: client ?? uiPreferencesClient(api) }));
  useEffect(() => {
    // A child may already have said who is signed in (its effect runs first): that one is not undone.
    if (!service.isAttached()) void service.attach(null);
    return () => {
      service.dispose();
    };
  }, [service]);
  return <PreferencesContext.Provider value={service}>{children}</PreferencesContext.Provider>;
}

/** Tells the service who is signed in: render it inside the session provider. */
export function PreferencesSessionBridge() {
  const session = useOptionalSession();
  const service = useOptionalPreferencesService();
  const user = session?.user?.name ?? null;
  useEffect(() => {
    if (service === null) return;
    void service.attach(user);
  }, [service, user]);
  return null;
}

