// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { ConnectionProvider } from '../api/ConnectionProvider';
import { socket, type SocketClient } from '../api';
import { ToastProvider } from '../components/ToastProvider';
import { I18nProvider } from '../i18n/I18nProvider';
import { InterfaceModeProvider } from '../shared/interfaceMode';
import { LayoutStyleProvider } from '../shared/layoutStyle';
import { PreferencesProvider, PreferencesSessionBridge } from '../shared/preferences';
import { SessionProvider } from './SessionProvider';

interface ProvidersProps {
  readonly children: ReactNode;
  /** WebSocket client of the application; tests pass a simulated one. */
  readonly socketClient?: SocketClient | undefined;
}

/**
 * Providers of the application, outermost first. Later tasks add theirs here. The preferences are
 * outside the session so the sign-in screen has the theme of the station. The session comes
 * before the connection: while the sign-in screen is shown, the WebSocket is not opened and no
 * module is rendered.
 */
export function Providers({ children, socketClient = socket }: ProvidersProps) {
  return (
    <I18nProvider>
      <PreferencesProvider>
        <SessionProvider>
          <PreferencesSessionBridge />
          <ConnectionProvider client={socketClient}>
            <InterfaceModeProvider>
              <LayoutStyleProvider>
                <ToastProvider>{children}</ToastProvider>
              </LayoutStyleProvider>
            </InterfaceModeProvider>
          </ConnectionProvider>
        </SessionProvider>
      </PreferencesProvider>
    </I18nProvider>
  );
}
