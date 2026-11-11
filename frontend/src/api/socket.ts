// SPDX-License-Identifier: GPL-3.0-or-later

import { isMonitorSnapshot, isServerMessage, isSystemStatusData } from './guards';
import { MONITOR_CHANNEL, SYSTEM_STATUS_CHANNEL } from './types';
import type {
  ChannelEvent,
  MonitorSnapshot,
  ServerMessage,
  SocketServerError,
  SystemStatusData,
} from './types';

/**
 * Client of the WebSocket endpoint (`docs/architecture/api-conventions.md#websocket`): one shared
 * connection for the whole interface, subscriptions by channel, automatic reconnection and an
 * observable connection state.
 */

/** Path of the endpoint. */
export const SOCKET_PATH = '/api/v1/ws';

/**
 * - `connecting`: the first connection is being established.
 * - `open`: connected; subscribed channels receive their events.
 * - `reconnecting`: the connection was lost or could not be made; a new attempt is scheduled or
 *   in progress. Subscribers have been told their data is stale.
 * - `closed`: not connected and not trying: before `connect()` and after `close()`.
 */
export type ConnectionState = 'connecting' | 'open' | 'reconnecting' | 'closed';

/** Receives the events of a channel. */
export interface SocketSubscriber<T> {
  /** A message of the channel whose data passed the check of the subscription. */
  onEvent: (event: ChannelEvent<T>) => void;
  /**
   * The connection was lost: the last data received is no longer current and will not be
   * refreshed until the connection is back (the server then sends the current value first).
   */
  onStale?: () => void;
  /** The server refused the subscription (unknown channel, limit…). */
  onError?: (error: SocketServerError) => void;
}

/** The part of the browser `WebSocket` the client uses; tests provide a simulated one. */
export interface SocketLike {
  readonly readyState: number;
  send: (data: string) => void;
  close: (code?: number, reason?: string) => void;
  onopen: ((event: unknown) => void) | null;
  onmessage: ((event: { data: unknown }) => void) | null;
  onclose: ((event: unknown) => void) | null;
  onerror: ((event: unknown) => void) | null;
}

export type SocketFactory = (url: string) => SocketLike;

/** `WebSocket.OPEN`. */
const READY_STATE_OPEN = 1;

/** Reconnection delays: they grow, vary at random and never pass the maximum. */
export interface BackoffOptions {
  /** Ceiling of the delay before the first retry, in milliseconds. */
  baseMs: number;
  /** Largest delay, in milliseconds. */
  maxMs: number;
  /** Share of the ceiling that varies at random, from 0 (none) to 1 (down to zero). */
  jitter: number;
  /** How long a connection must stay open before the delays start over, in milliseconds. */
  stableAfterMs: number;
}

export const DEFAULT_BACKOFF: BackoffOptions = {
  baseMs: 500,
  maxMs: 30_000,
  jitter: 0.5,
  stableAfterMs: 10_000,
};

/**
 * Delay before retry number `attempt` (0 for the first): `baseMs` doubled per attempt up to
 * `maxMs`, then reduced by a random share of at most `jitter` so that many clients do not retry
 * together. `random` returns a number in [0, 1).
 */
export function reconnectDelay(
  attempt: number,
  random: () => number,
  options: BackoffOptions = DEFAULT_BACKOFF,
): number {
  const exponent = Math.min(Math.max(attempt, 0), 30);
  const ceiling = Math.min(options.maxMs, options.baseMs * 2 ** exponent);
  const jitter = Math.min(Math.max(options.jitter, 0), 1);
  const share = Math.min(Math.max(random(), 0), 1);
  return Math.round(ceiling * (1 - jitter * share));
}

export interface SocketClientOptions {
  /** URL of the endpoint; by default the one of the page (`ws:` or `wss:` as the page). */
  url?: string | (() => string);
  /** Creates the socket; the browser's `WebSocket` by default. */
  createSocket?: SocketFactory;
  /** Random numbers in [0, 1) for the reconnection delays. */
  random?: () => number;
  backoff?: Partial<BackoffOptions>;
}

export interface SocketClient {
  /** Connects, and keeps reconnecting until `close()`. Does nothing when already started. */
  connect: () => void;
  /** Disconnects and stops reconnecting. Subscriptions are kept: `connect()` restores them. */
  close: () => void;
  getState: () => ConnectionState;
  /** Calls `listener` at every change of the connection state; returns the way to stop. */
  onStateChange: (listener: (state: ConnectionState) => void) => () => void;
  /**
   * Subscribes to a channel. `accept` checks the data of each message; a message whose data it
   * rejects is ignored. Several subscribers of a channel share one subscription of the
   * connection; a new one receives the last message at once when there is a current one.
   * Returns the way to unsubscribe.
   */
  subscribe: <T>(
    channel: string,
    accept: (data: unknown) => data is T,
    subscriber: SocketSubscriber<T>,
  ) => () => void;
  /** Subscribes to `system.status`. */
  subscribeSystemStatus: (subscriber: SocketSubscriber<SystemStatusData>) => () => void;
  /** Subscribes to `monitor.snapshot`. */
  subscribeMonitor: (subscriber: SocketSubscriber<MonitorSnapshot>) => () => void;
}

interface Registered {
  accept: (data: unknown) => boolean;
  subscriber: SocketSubscriber<never>;
  /** Delivers an event whose data was accepted. */
  deliver: (event: ChannelEvent) => void;
}

interface ChannelEntry {
  registered: Set<Registered>;
  /** Identifier of the subscribe request in flight or accepted; `null` when none was sent. */
  requestId: string | null;
  /** The last message of this connection; cleared when the connection is lost. */
  last: ChannelEvent | null;
}

function defaultUrl(): string {
  const { protocol, host } = window.location;
  return `${protocol === 'https:' ? 'wss' : 'ws'}://${host}${SOCKET_PATH}`;
}

export function createSocketClient(options: SocketClientOptions = {}): SocketClient {
  const backoff: BackoffOptions = { ...DEFAULT_BACKOFF, ...options.backoff };
  const random = options.random ?? Math.random;
  const createSocket: SocketFactory =
    options.createSocket ?? ((url) => new WebSocket(url) as unknown as SocketLike);
  const resolveUrl = (): string => {
    const { url } = options;
    return typeof url === 'function' ? url() : (url ?? defaultUrl());
  };

  let state: ConnectionState = 'closed';
  let socket: SocketLike | null = null;
  let attempt = 0;
  let retryTimer: ReturnType<typeof setTimeout> | null = null;
  let stableTimer: ReturnType<typeof setTimeout> | null = null;
  let requestCounter = 0;
  const channels = new Map<string, ChannelEntry>();
  const stateListeners = new Set<(state: ConnectionState) => void>();

  function setState(next: ConnectionState): void {
    if (state === next) {
      return;
    }
    state = next;
    for (const listener of [...stateListeners]) {
      listener(next);
    }
  }

  function isOpen(): boolean {
    return socket?.readyState === READY_STATE_OPEN;
  }

  /** Sends a message when the connection is open; nothing is ever queued for later. */
  function send(message: Record<string, unknown>): boolean {
    if (socket === null || !isOpen()) {
      return false;
    }
    socket.send(JSON.stringify(message));
    return true;
  }

  function nextId(): string {
    requestCounter += 1;
    return `c${String(requestCounter)}`;
  }

  /** Subscriptions are state: they are asked again on every new connection. */
  function requestSubscription(channel: string, entry: ChannelEntry): void {
    const id = nextId();
    if (send({ type: 'subscribe', id, channel })) {
      entry.requestId = id;
    }
  }

  function markStale(): void {
    for (const entry of channels.values()) {
      entry.requestId = null;
      entry.last = null;
      for (const { subscriber } of [...entry.registered]) {
        subscriber.onStale?.();
      }
    }
  }

  function clearTimers(): void {
    if (retryTimer !== null) {
      clearTimeout(retryTimer);
      retryTimer = null;
    }
    if (stableTimer !== null) {
      clearTimeout(stableTimer);
      stableTimer = null;
    }
  }

  function handleMessage(message: ServerMessage): void {
    switch (message.type) {
      case 'event': {
        const entry = channels.get(message.channel);
        if (entry === undefined) {
          return;
        }
        entry.last = message;
        for (const registered of [...entry.registered]) {
          if (registered.accept(message.data)) {
            registered.deliver(message);
          }
        }
        return;
      }
      case 'error': {
        if (message.id === null) {
          return;
        }
        for (const entry of channels.values()) {
          if (entry.requestId === message.id) {
            entry.requestId = null;
            for (const { subscriber } of [...entry.registered]) {
              subscriber.onError?.(message.error);
            }
          }
        }
        return;
      }
      case 'subscribed':
      case 'unsubscribed':
        return;
    }
  }

  function onLoss(lost: SocketLike): void {
    if (socket !== lost) {
      return;
    }
    socket = null;
    if (stableTimer !== null) {
      clearTimeout(stableTimer);
      stableTimer = null;
    }
    if (state === 'closed') {
      return;
    }
    // Subscribers learn at the moment of the loss that their data stopped being current.
    const wasOpen = state === 'open';
    setState('reconnecting');
    if (wasOpen) {
      markStale();
    }
    scheduleRetry();
  }

  function scheduleRetry(): void {
    const delay = reconnectDelay(attempt, random, backoff);
    attempt += 1;
    retryTimer = setTimeout(() => {
      retryTimer = null;
      open();
    }, delay);
  }

  function open(): void {
    let created: SocketLike;
    try {
      created = createSocket(resolveUrl());
    } catch {
      // The socket could not even be created (an invalid address): try again later.
      setState('reconnecting');
      scheduleRetry();
      return;
    }
    socket = created;
    created.onopen = () => {
      if (socket !== created) {
        return;
      }
      setState('open');
      stableTimer = setTimeout(() => {
        stableTimer = null;
        attempt = 0;
      }, backoff.stableAfterMs);
      for (const [channel, entry] of channels) {
        if (entry.registered.size > 0) {
          requestSubscription(channel, entry);
        }
      }
    };
    created.onmessage = (event) => {
      if (socket !== created || typeof event.data !== 'string') {
        return;
      }
      let parsed: unknown;
      try {
        parsed = JSON.parse(event.data);
      } catch {
        return;
      }
      if (isServerMessage(parsed)) {
        handleMessage(parsed);
      }
    };
    created.onerror = () => {
      // The close event follows an error; the loss is handled there.
    };
    created.onclose = () => {
      onLoss(created);
    };
  }

  function connect(): void {
    if (state !== 'closed') {
      return;
    }
    attempt = 0;
    setState('connecting');
    open();
  }

  function close(): void {
    if (state === 'closed') {
      return;
    }
    const wasOpen = state === 'open';
    clearTimers();
    const closing = socket;
    socket = null;
    setState('closed');
    if (closing !== null) {
      closing.onopen = null;
      closing.onmessage = null;
      closing.onerror = null;
      closing.onclose = null;
      closing.close(1000, 'client closing');
    }
    if (wasOpen) {
      markStale();
    }
  }

  function subscribe<T>(
    channel: string,
    accept: (data: unknown) => data is T,
    subscriber: SocketSubscriber<T>,
  ): () => void {
    const registered: Registered = {
      accept,
      subscriber,
      deliver: (event) => {
        subscriber.onEvent(event as ChannelEvent<T>);
      },
    };
    let entry = channels.get(channel);
    const isNew = entry === undefined;
    if (entry === undefined) {
      entry = { registered: new Set(), requestId: null, last: null };
      channels.set(channel, entry);
    }
    entry.registered.add(registered);
    if (isNew || entry.requestId === null) {
      if (isOpen()) {
        requestSubscription(channel, entry);
      }
    } else if (entry.last !== null && accept(entry.last.data)) {
      // The channel is already subscribed: give the newcomer the current value.
      registered.deliver(entry.last);
    }

    let active = true;
    return () => {
      if (!active) {
        return;
      }
      active = false;
      const current = channels.get(channel);
      if (current === undefined) {
        return;
      }
      current.registered.delete(registered);
      if (current.registered.size === 0) {
        channels.delete(channel);
        if (current.requestId !== null) {
          send({ type: 'unsubscribe', id: nextId(), channel });
        }
      }
    };
  }

  return {
    connect,
    close,
    getState: () => state,
    onStateChange: (listener) => {
      stateListeners.add(listener);
      return () => {
        stateListeners.delete(listener);
      };
    },
    subscribe,
    subscribeSystemStatus: (subscriber) =>
      subscribe(SYSTEM_STATUS_CHANNEL, isSystemStatusData, subscriber),
    subscribeMonitor: (subscriber) => subscribe(MONITOR_CHANNEL, isMonitorSnapshot, subscriber),
  };
}
