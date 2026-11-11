// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { ConnectionState } from './socket';

/**
 * What the operator is told about the connection to the application. One source of truth: the
 * `ConnectionProvider` reads the WebSocket client once; screens read this value and never inspect
 * the socket.
 *
 * - `connected`: real-time data arrives.
 * - `reconnecting`: the connection is being established or was lost and is being retried.
 * - `disconnected`: not connected and not trying.
 */
export type ConnectionStatus = 'connected' | 'reconnecting' | 'disconnected';

export interface Connection {
  readonly status: ConnectionStatus;
  /**
   * Real-time values are not current: the connection was lost or never established, and the last
   * value received cannot be trusted. False while the first connection is being made.
   */
  readonly stale: boolean;
}

export function connectionFromState(state: ConnectionState): Connection {
  switch (state) {
    case 'open':
      return { status: 'connected', stale: false };
    case 'connecting':
      return { status: 'reconnecting', stale: false };
    case 'reconnecting':
      return { status: 'reconnecting', stale: true };
    case 'closed':
      return { status: 'disconnected', stale: true };
  }
}

export const ConnectionContext = createContext<Connection | null>(null);

/** The connection status; throws outside a `ConnectionProvider`. */
export function useConnection(): Connection {
  const value = useContext(ConnectionContext);
  if (value === null) {
    throw new Error('useConnection must be used inside a ConnectionProvider');
  }
  return value;
}
