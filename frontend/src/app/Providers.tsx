// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { ConnectionProvider } from '../api/ConnectionProvider';
import { socket, type SocketClient } from '../api';
import { ToastProvider } from '../components/ToastProvider';
import { I18nProvider } from '../i18n/I18nProvider';
import { InterfaceModeProvider } from '../shared/interfaceMode';

interface ProvidersProps {
  readonly children: ReactNode;
  /** WebSocket client of the application; tests pass a simulated one. */
  readonly socketClient?: SocketClient | undefined;
}

/** Providers of the application, outermost first. Later tasks add theirs here. */
export function Providers({ children, socketClient = socket }: ProvidersProps) {
  return (
    <I18nProvider>
      <ConnectionProvider client={socketClient}>
        <InterfaceModeProvider>
          <ToastProvider>{children}</ToastProvider>
        </InterfaceModeProvider>
      </ConnectionProvider>
    </I18nProvider>
  );
}
