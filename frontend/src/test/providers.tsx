// SPDX-License-Identifier: GPL-3.0-or-later

import { useState, type ReactNode } from 'react';

import { ConnectionProvider } from '../api/ConnectionProvider';
import type { ConnectionState, SocketClient } from '../api/socket';
import { ToastProvider } from '../components/ToastProvider';
import { I18nProvider } from '../i18n/I18nProvider';
import type { Language } from '../i18n/language';
import { InterfaceModeProvider, type InterfaceMode } from '../shared/interfaceMode';
import { LayoutStyleProvider } from '../shared/layoutStyle';

/** A WebSocket client whose connection state the test sets; it never opens a network connection. */
export interface FakeSocketClient extends SocketClient {
  setState: (state: ConnectionState) => void;
}

export function fakeSocketClient(initial: ConnectionState = 'open'): FakeSocketClient {
  let state = initial;
  const listeners = new Set<(state: ConnectionState) => void>();
  return {
    connect: () => undefined,
    close: () => undefined,
    getState: () => state,
    onStateChange: (listener) => {
      listeners.add(listener);
      return () => {
        listeners.delete(listener);
      };
    },
    subscribe: () => () => undefined,
    subscribeSpectrum: () => () => undefined,
    subscribeSystemStatus: () => () => undefined,
    subscribeMonitor: () => () => undefined,
    setState: (next) => {
      state = next;
      for (const listener of listeners) listener(next);
    },
  };
}

interface TestProvidersProps {
  readonly children: ReactNode;
  readonly socketClient?: SocketClient | undefined;
  readonly language?: Language | undefined;
  /** The interface mode to start in; by default it is read from the browser storage, as in the application. */
  readonly mode?: InterfaceMode | undefined;
}

/** The providers of the application with a simulated connection (open by default). */
export function TestProviders({ children, socketClient, language, mode }: TestProvidersProps) {
  const [fallback] = useState(() => fakeSocketClient());
  return (
    <I18nProvider initialLanguage={language}>
      <ConnectionProvider client={socketClient ?? fallback}>
        <InterfaceModeProvider initialMode={mode}>
          <LayoutStyleProvider>
            <ToastProvider>{children}</ToastProvider>
          </LayoutStyleProvider>
        </InterfaceModeProvider>
      </ConnectionProvider>
    </I18nProvider>
  );
}
