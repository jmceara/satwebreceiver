// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useMemo, useSyncExternalStore, type ReactNode } from 'react';

import { ConnectionContext, connectionFromState, type Connection } from './connection';
import type { SocketClient } from './socket';

interface ConnectionProviderProps {
  /** The WebSocket client; the application passes the shared `socket`. */
  readonly client: SocketClient;
  readonly children: ReactNode;
}

/**
 * Starts the shared WebSocket connection while the application is shown and publishes its status.
 * `connect()` does nothing when the connection was already started.
 */
export function ConnectionProvider({ client, children }: ConnectionProviderProps) {
  const state = useSyncExternalStore(client.onStateChange, client.getState);

  useEffect(() => {
    client.connect();
    return () => {
      client.close();
    };
  }, [client]);

  const value = useMemo<Connection>(() => connectionFromState(state), [state]);
  return <ConnectionContext.Provider value={value}>{children}</ConnectionContext.Provider>;
}
