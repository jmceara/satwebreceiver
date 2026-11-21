// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useMemo, useSyncExternalStore, type ReactNode } from 'react';

import { useOptionalSession } from '../app/session';
import { ConnectionContext, connectionFromState, connectionKey, type Connection } from './connection';
import type { SocketClient } from './socket';

interface ConnectionProviderProps {
  /** The WebSocket client; the application passes the shared `socket`. */
  readonly client: SocketClient;
  readonly children: ReactNode;
}

/**
 * Starts the shared WebSocket connection while the application is shown and the session allows it,
 * and publishes its status. While nobody is signed in the connection stays closed, so a refused
 * handshake is never retried in a loop.
 */
export function ConnectionProvider({ client, children }: ConnectionProviderProps) {
  const state = useSyncExternalStore(client.onStateChange, client.getState);
  const key = connectionKey(useOptionalSession());

  useEffect(() => {
    if (key === null) return undefined;
    client.connect();
    return () => {
      client.close();
    };
  }, [client, key]);

  const value = useMemo<Connection>(() => connectionFromState(state), [state]);
  return <ConnectionContext.Provider value={value}>{children}</ConnectionContext.Provider>;
}
