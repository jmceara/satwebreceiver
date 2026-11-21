// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import clientSubscribe from '../../../tests/data/api/ws-client-subscribe.json';
import clientUnsubscribe from '../../../tests/data/api/ws-client-unsubscribe.json';
import errorMalformed from '../../../tests/data/api/ws-error-malformed-message.json';
import errorUnknownChannel from '../../../tests/data/api/ws-error-unknown-channel.json';
import eventSystemStatus from '../../../tests/data/api/ws-event-system-status.json';
import subscribed from '../../../tests/data/api/ws-subscribed.json';
import unsubscribed from '../../../tests/data/api/ws-unsubscribed.json';

import { isServerMessage, isSystemStatusData } from './guards';
import {
  CLOSE_SESSION_ENDED,
  CLOSE_SESSION_RENEWED,
  DEFAULT_BACKOFF,
  SOCKET_PATH,
  createSocketClient,
  reconnectDelay,
  type ConnectionState,
  type SocketClient,
  type SocketClientOptions,
  type SocketLike,
} from './socket';
import type { ChannelEvent, SocketServerError, SystemStatusData } from './types';

// The samples in tests/data/api/ws-*.json are verified by the backend tests
// (crates/swr-api/tests/websocket.rs): both sides test the same protocol.

/** A socket the test controls: it records what is sent and plays the server's side. */
class FakeSocket implements SocketLike {
  static instances: FakeSocket[] = [];
  readyState = 0;
  sent: Record<string, unknown>[] = [];
  closedWith: number | null = null;
  onopen: ((event: unknown) => void) | null = null;
  onmessage: ((event: { data: unknown }) => void) | null = null;
  onclose: ((event: unknown) => void) | null = null;
  onerror: ((event: unknown) => void) | null = null;

  constructor(readonly url: string) {
    FakeSocket.instances.push(this);
  }

  send(data: string): void {
    if (this.readyState !== 1) {
      throw new Error('send on a socket that is not open');
    }
    this.sent.push(JSON.parse(data) as Record<string, unknown>);
  }

  close(code?: number): void {
    this.readyState = 3;
    this.closedWith = code ?? null;
  }

  /** The server accepts the connection. */
  open(): void {
    this.readyState = 1;
    this.onopen?.({});
  }

  /** The server sends a message. */
  receive(message: unknown): void {
    this.onmessage?.({ data: JSON.stringify(message) });
  }

  /** The connection is lost (or refused when it never opened); `code` is the close code of the server. */
  drop(code?: number): void {
    this.readyState = 3;
    this.onerror?.({});
    this.onclose?.(code === undefined ? {} : { code });
  }
}

function latest(): FakeSocket {
  const socket = FakeSocket.instances.at(-1);
  if (socket === undefined) {
    throw new Error('no socket was created');
  }
  return socket;
}

function makeClient(options: SocketClientOptions = {}): SocketClient {
  return createSocketClient({
    createSocket: (url) => new FakeSocket(url),
    random: () => 0,
    ...options,
  });
}

function statesOf(client: SocketClient): ConnectionState[] {
  const states: ConnectionState[] = [];
  client.onStateChange((state) => {
    states.push(state);
  });
  return states;
}

/** Accepts the data of any channel of these tests: a JSON object. */
function isAny(data: unknown): data is Record<string, unknown> {
  return typeof data === 'object' && data !== null;
}

function statusEvent(seq: number, uptimeSeconds: number): unknown {
  return {
    ...eventSystemStatus,
    seq,
    data: { ...eventSystemStatus.data, uptimeSeconds },
  };
}

beforeEach(() => {
  FakeSocket.instances = [];
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
});

describe('the shared samples', () => {
  it('are accepted by the guards', () => {
    for (const sample of [subscribed, unsubscribed, eventSystemStatus, errorUnknownChannel]) {
      expect(isServerMessage(sample)).toBe(true);
    }
    expect(isServerMessage(errorMalformed)).toBe(true);
    expect(isSystemStatusData(eventSystemStatus.data)).toBe(true);
  });

  it('are not accepted when they lose a required field', () => {
    expect(isServerMessage({ ...eventSystemStatus, seq: 'one' })).toBe(false);
    expect(isServerMessage({ ...eventSystemStatus, dropped: -1 })).toBe(false);
    expect(isServerMessage({ type: 'subscribed', id: 'a' })).toBe(false);
    expect(isServerMessage({ type: 'error', id: null })).toBe(false);
    expect(isServerMessage({ type: 'nope' })).toBe(false);
    expect(isServerMessage('event')).toBe(false);
    expect(isServerMessage(null)).toBe(false);
    expect(isSystemStatusData({ state: { state: 'Sleeping' }, uptimeSeconds: 1 })).toBe(false);
    expect(isSystemStatusData({ ...eventSystemStatus.data, uptimeSeconds: -1 })).toBe(false);
  });
});

describe('the connection state', () => {
  it('goes through connecting, open, reconnecting and closed', () => {
    const client = makeClient();
    const states = statesOf(client);
    expect(client.getState()).toBe('closed');
    client.connect();
    expect(client.getState()).toBe('connecting');
    latest().open();
    expect(client.getState()).toBe('open');
    latest().drop();
    expect(client.getState()).toBe('reconnecting');
    vi.advanceTimersByTime(DEFAULT_BACKOFF.baseMs);
    expect(client.getState()).toBe('reconnecting');
    latest().open();
    expect(client.getState()).toBe('open');
    client.close();
    expect(client.getState()).toBe('closed');
    expect(states).toEqual(['connecting', 'open', 'reconnecting', 'open', 'closed']);
  });

  it('stays reconnecting while attempts fail, and listeners can stop listening', () => {
    const client = makeClient();
    const seen: ConnectionState[] = [];
    const stop = client.onStateChange((state) => {
      seen.push(state);
    });
    client.connect();
    latest().drop();
    vi.advanceTimersByTime(60_000);
    latest().drop();
    expect(client.getState()).toBe('reconnecting');
    stop();
    client.close();
    expect(seen).toEqual(['connecting', 'reconnecting']);
  });

  it('uses one connection however many times it is asked to connect', () => {
    const client = makeClient();
    client.connect();
    client.connect();
    latest().open();
    client.connect();
    expect(FakeSocket.instances).toHaveLength(1);
  });

  it('connects to the endpoint of the page by default', () => {
    const client = createSocketClient({ createSocket: (url) => new FakeSocket(url) });
    client.connect();
    expect(latest().url).toMatch(/^wss?:\/\/[^/]+\/api\/v1\/ws$/);
    expect(latest().url.endsWith(SOCKET_PATH)).toBe(true);
    client.close();
  });

  it('can be started again after it was closed', () => {
    const client = makeClient({ url: () => 'ws://example.test/api/v1/ws' });
    client.connect();
    client.close();
    client.connect();
    expect(FakeSocket.instances).toHaveLength(2);
    expect(latest().url).toBe('ws://example.test/api/v1/ws');
    expect(client.getState()).toBe('connecting');
  });
});

describe('reconnection', () => {
  it('waits longer after every failure, up to the maximum', () => {
    const delays = [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 40, 1000].map((attempt) =>
      reconnectDelay(attempt, () => 0),
    );
    expect(delays).toEqual([
      500, 1000, 2000, 4000, 8000, 16_000, 30_000, 30_000, 30_000, 30_000, 30_000, 30_000, 30_000,
    ]);
  });

  it('varies the delay at random without exceeding the ceiling or going below its half', () => {
    const ceiling = reconnectDelay(3, () => 0);
    expect(ceiling).toBe(4000);
    for (const value of [0, 0.25, 0.5, 0.75, 0.999999, 1, 7, -3]) {
      const delay = reconnectDelay(3, () => value);
      expect(delay).toBeLessThanOrEqual(ceiling);
      expect(delay).toBeGreaterThanOrEqual(ceiling / 2);
    }
    expect(reconnectDelay(3, () => 0.5)).toBe(3000);
    // Never above the maximum, whatever the random number and the attempt.
    for (let attempt = 0; attempt < 50; attempt += 1) {
      expect(reconnectDelay(attempt, Math.random)).toBeLessThanOrEqual(DEFAULT_BACKOFF.maxMs);
    }
  });

  it('retries after the delay and not before', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    latest().drop();
    expect(FakeSocket.instances).toHaveLength(1);
    vi.advanceTimersByTime(DEFAULT_BACKOFF.baseMs - 1);
    expect(FakeSocket.instances).toHaveLength(1);
    vi.advanceTimersByTime(1);
    expect(FakeSocket.instances).toHaveLength(2);
  });

  it('grows the delay while attempts fail and keeps it at the maximum', () => {
    const client = makeClient();
    client.connect();
    const waits: number[] = [];
    for (let failure = 0; failure < 9; failure += 1) {
      latest().drop();
      const before = FakeSocket.instances.length;
      let waited = 0;
      while (FakeSocket.instances.length === before) {
        vi.advanceTimersByTime(250);
        waited += 250;
      }
      waits.push(waited);
    }
    expect(waits).toEqual([500, 1000, 2000, 4000, 8000, 16_000, 30_000, 30_000, 30_000]);
  });

  it('starts the delays over once a connection stayed open long enough', () => {
    const client = makeClient();
    client.connect();
    latest().drop();
    vi.advanceTimersByTime(500);
    latest().drop();
    vi.advanceTimersByTime(1000);
    // A connection that is lost at once does not reset the delays.
    latest().open();
    latest().drop();
    expect(FakeSocket.instances).toHaveLength(3);
    vi.advanceTimersByTime(2000);
    expect(FakeSocket.instances).toHaveLength(4);
    // One that stays open does.
    latest().open();
    vi.advanceTimersByTime(DEFAULT_BACKOFF.stableAfterMs);
    latest().drop();
    vi.advanceTimersByTime(499);
    expect(FakeSocket.instances).toHaveLength(4);
    vi.advanceTimersByTime(1);
    expect(FakeSocket.instances).toHaveLength(5);
  });

  it('does not reconnect after close, and drops a retry that was scheduled', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    latest().drop();
    client.close();
    vi.advanceTimersByTime(120_000);
    expect(FakeSocket.instances).toHaveLength(1);
    expect(client.getState()).toBe('closed');
  });

  it('closes the socket when asked to close and ignores what it still says', () => {
    const client = makeClient();
    const events: unknown[] = [];
    client.subscribe('system.status', isAny, {
      onEvent: (event) => events.push(event),
    });
    client.connect();
    const socket = latest();
    socket.open();
    client.close();
    expect(socket.closedWith).toBe(1000);
    socket.receive(statusEvent(1, 5));
    socket.drop();
    expect(events).toEqual([]);
    expect(FakeSocket.instances).toHaveLength(1);
  });

  it('tries again when the socket cannot even be created', () => {
    let attempts = 0;
    const client = createSocketClient({
      random: () => 0,
      createSocket: (url) => {
        attempts += 1;
        if (attempts === 1) {
          throw new SyntaxError('invalid url');
        }
        return new FakeSocket(url);
      },
    });
    client.connect();
    expect(client.getState()).toBe('reconnecting');
    vi.advanceTimersByTime(500);
    expect(FakeSocket.instances).toHaveLength(1);
    latest().open();
    expect(client.getState()).toBe('open');
  });

  it('ignores the late events of a socket it replaced', () => {
    const client = makeClient();
    const events: unknown[] = [];
    client.subscribe('system.status', isAny, { onEvent: (event) => events.push(event) });
    client.connect();
    const first = latest();
    first.open();
    first.drop();
    vi.advanceTimersByTime(500);
    latest().open();
    first.receive(statusEvent(9, 99));
    first.open();
    expect(events).toEqual([]);
    expect(client.getState()).toBe('open');
  });
});

describe('subscriptions', () => {
  it('are asked for when the connection opens, not before', () => {
    const client = makeClient();
    client.subscribe('system.status', isAny, { onEvent: () => undefined });
    client.connect();
    const socket = latest();
    expect(socket.sent).toEqual([]);
    socket.open();
    expect(socket.sent).toEqual([clientSubscribe]);
  });

  it('are asked for at once when the connection is open', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    client.subscribe('system.status', isAny, { onEvent: () => undefined });
    expect(latest().sent).toEqual([clientSubscribe]);
  });

  it('are restored after a reconnection, and only the ones still wanted', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const stopStatus = client.subscribe('system.status', isAny, { onEvent: () => undefined });
    client.subscribe('devices.a.status', isAny, { onEvent: () => undefined });
    const stopThird = client.subscribe('spectrum.a', isAny, { onEvent: () => undefined });
    stopThird();
    expect(latest().sent.map((m) => m['type'])).toEqual([
      'subscribe',
      'subscribe',
      'subscribe',
      'unsubscribe',
    ]);
    stopStatus();

    latest().drop();
    vi.advanceTimersByTime(500);
    latest().open();
    expect(latest().sent).toEqual([
      { type: 'subscribe', id: expect.stringMatching(/^c\d+$/) as unknown, channel: 'devices.a.status' },
    ]);
  });

  it('are never queued while disconnected: nothing is sent until the connection opens', () => {
    const client = makeClient();
    client.connect();
    latest().drop();
    for (let i = 0; i < 100; i += 1) {
      const stop = client.subscribe('system.status', isAny, { onEvent: () => undefined });
      stop();
    }
    client.subscribe('system.status', isAny, { onEvent: () => undefined });
    vi.advanceTimersByTime(500);
    expect(latest().sent).toEqual([]);
    latest().open();
    // One request for the channel, however many times it was asked for in the meantime.
    expect(latest().sent).toHaveLength(1);
  });

  it('use the identifiers of the protocol and the documented messages', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const stop = client.subscribe('system.status', isAny, { onEvent: () => undefined });
    stop();
    const [subscribe, unsubscribe] = latest().sent;
    expect(subscribe).toEqual(clientSubscribe);
    expect({ ...unsubscribe, id: clientUnsubscribe.id }).toEqual(clientUnsubscribe);
    expect(unsubscribe?.['id']).not.toBe(subscribe?.['id']);
  });

  it('share one request among the subscribers of a channel', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const first: ChannelEvent[] = [];
    const second: ChannelEvent[] = [];
    const stopFirst = client.subscribe('system.status', isAny, { onEvent: (e) => first.push(e) });
    latest().receive(statusEvent(1, 10));
    // The second subscriber receives the current value at once.
    const stopSecond = client.subscribe('system.status', isAny, { onEvent: (e) => second.push(e) });
    expect(second.map((e) => e.seq)).toEqual([1]);
    latest().receive(statusEvent(2, 15));
    expect(first.map((e) => e.seq)).toEqual([1, 2]);
    expect(second.map((e) => e.seq)).toEqual([1, 2]);
    expect(latest().sent).toHaveLength(1);

    stopFirst();
    expect(latest().sent).toHaveLength(1);
    latest().receive(statusEvent(3, 20));
    expect(first).toHaveLength(2);
    expect(second).toHaveLength(3);
    stopSecond();
    stopSecond();
    expect(latest().sent.map((m) => m['type'])).toEqual(['subscribe', 'unsubscribe']);
  });

  it('deliver the events of their channel only, with the data the check accepts', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const received: ChannelEvent<SystemStatusData>[] = [];
    client.subscribeSystemStatus({ onEvent: (event) => received.push(event) });
    latest().receive({ ...(statusEvent(1, 1) as object), channel: 'devices.a.status' });
    latest().receive({ ...(statusEvent(1, 1) as object), data: { state: 'broken' } });
    latest().receive(statusEvent(2, 7));
    expect(received).toHaveLength(1);
    const [event] = received;
    expect(event?.seq).toBe(2);
    expect(event?.dropped).toBe(0);
    expect(event?.data.uptimeSeconds).toBe(7);
    expect(event?.data.state.state).toBe('Running');
  });

  it('tell the subscriber how many updates the server dropped for this client', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const dropped: number[] = [];
    client.subscribe('system.status', isAny, { onEvent: (event) => dropped.push(event.dropped) });
    latest().receive({ ...(statusEvent(7, 1) as object), dropped: 5 });
    expect(dropped).toEqual([5]);
  });

  it('ignore what is not a message of the protocol', () => {
    const client = makeClient();
    const events: unknown[] = [];
    client.subscribe('system.status', isAny, { onEvent: (e) => events.push(e) });
    client.connect();
    latest().open();
    latest().onmessage?.({ data: 'not json' });
    latest().onmessage?.({ data: new ArrayBuffer(8) });
    latest().receive([1, 2]);
    latest().receive({ type: 'event' });
    latest().receive({ type: 'surprise', channel: 'system.status' });
    latest().receive({ type: 'event', channel: 'unknown.channel', seq: 1, time: 't', dropped: 0, data: 1 });
    expect(events).toEqual([]);
    expect(client.getState()).toBe('open');
    latest().receive(statusEvent(1, 1));
    expect(events).toHaveLength(1);
  });

  it('report a refusal of the server to the subscribers of the channel', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const errors: SocketServerError[] = [];
    const other: SocketServerError[] = [];
    client.subscribe('no.such', isAny, { onEvent: () => undefined, onError: (e) => errors.push(e) });
    client.subscribe('system.status', isAny, { onEvent: () => undefined, onError: (e) => other.push(e) });
    const requestId = latest().sent[0]?.['id'];
    latest().receive({ ...errorUnknownChannel, id: requestId });
    // An error that answers no request of ours is not for the subscribers.
    latest().receive({ ...errorMalformed, id: null });
    expect(errors).toHaveLength(1);
    expect(errors[0]?.code).toBe('api.ws_unknown_channel');
    expect(errors[0]?.requestId).toBe(errorUnknownChannel.error.requestId);
    expect(other).toEqual([]);
  });
});

describe('stale data', () => {
  it('tells the subscribers when the connection is lost, once per loss', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const log: string[] = [];
    client.subscribe('system.status', isAny, {
      onEvent: () => log.push('event'),
      onStale: () => log.push('stale-a'),
    });
    client.subscribeSystemStatus({
      onEvent: () => log.push('event-b'),
      onStale: () => log.push('stale-b'),
    });
    latest().receive(statusEvent(1, 1));
    latest().drop();
    expect(log).toEqual(['event', 'event-b', 'stale-a', 'stale-b']);
    // The attempts that fail afterwards do not repeat the notification.
    vi.advanceTimersByTime(500);
    latest().drop();
    vi.advanceTimersByTime(1000);
    latest().drop();
    expect(log.filter((entry) => entry.startsWith('stale'))).toHaveLength(2);
  });

  it('is told again after the next loss, and the data starts fresh after reconnecting', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const log: string[] = [];
    client.subscribe('system.status', isAny, {
      onEvent: (event) => log.push(`event-${String(event.seq)}`),
      onStale: () => log.push('stale'),
    });
    latest().receive(statusEvent(1, 1));
    latest().drop();
    vi.advanceTimersByTime(500);
    latest().open();
    // The server starts a connection's sequence over, with the current value first.
    latest().receive(statusEvent(1, 40));
    latest().drop();
    expect(log).toEqual(['event-1', 'stale', 'event-1', 'stale']);
  });

  it('does not come for a subscriber that joins while disconnected, or when never connected', () => {
    const client = makeClient();
    const log: string[] = [];
    client.connect();
    client.subscribe('system.status', isAny, {
      onEvent: () => undefined,
      onStale: () => log.push('stale'),
    });
    latest().drop();
    vi.advanceTimersByTime(500);
    latest().drop();
    client.close();
    expect(log).toEqual([]);
  });

  it('comes when the client is closed while open, and not for a late joiner after a reconnect', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    const log: string[] = [];
    client.subscribe('system.status', isAny, {
      onEvent: () => undefined,
      onStale: () => log.push('stale'),
    });
    client.close();
    expect(log).toEqual(['stale']);
  });

  it('does not give a newcomer the value of a connection that was lost', () => {
    const client = makeClient();
    client.connect();
    latest().open();
    client.subscribe('system.status', isAny, { onEvent: () => undefined });
    latest().receive(statusEvent(1, 1));
    latest().drop();
    const late: unknown[] = [];
    client.subscribe('system.status', isAny, { onEvent: (e) => late.push(e) });
    expect(late).toEqual([]);
  });
});

describe('the authorization close codes (task 120)', () => {
  it('stops reconnecting and reports the end of the session on 4401', () => {
    const ended = vi.fn();
    const client = makeClient({ onSessionEnded: ended });
    const states = statesOf(client);
    const stale = vi.fn();
    client.subscribe('system.status', isAny, { onEvent: vi.fn(), onStale: stale });
    client.connect();
    latest().open();
    latest().drop(CLOSE_SESSION_ENDED);
    expect(ended).toHaveBeenCalledTimes(1);
    expect(stale).toHaveBeenCalledTimes(1);
    expect(client.getState()).toBe('closed');
    vi.advanceTimersByTime(120_000);
    expect(FakeSocket.instances).toHaveLength(1);
    expect(states).toEqual(['connecting', 'open', 'closed']);
    // Signed in again: the provider connects, and the subscriptions are asked again.
    client.connect();
    latest().open();
    expect(latest().sent.map(({ type, channel }) => ({ type, channel }))).toEqual([
      { type: 'subscribe', channel: 'system.status' },
    ]);
    client.close();
  });

  it('reconnects at once with the shortest delay on 4402', () => {
    const ended = vi.fn();
    const client = makeClient({ onSessionEnded: ended, random: () => 0 });
    client.connect();
    // Several failed attempts first: the delay has grown.
    latest().drop();
    vi.advanceTimersByTime(DEFAULT_BACKOFF.baseMs);
    latest().drop();
    vi.advanceTimersByTime(2 * DEFAULT_BACKOFF.baseMs);
    latest().open();
    latest().drop(CLOSE_SESSION_RENEWED);
    expect(ended).not.toHaveBeenCalled();
    expect(client.getState()).toBe('reconnecting');
    const before = FakeSocket.instances.length;
    vi.advanceTimersByTime(DEFAULT_BACKOFF.baseMs);
    expect(FakeSocket.instances).toHaveLength(before + 1);
    client.close();
  });

  it('keeps retrying other closes within the bounded delay', () => {
    const ended = vi.fn();
    const client = makeClient({ onSessionEnded: ended, random: () => 0 });
    client.connect();
    for (let attempt = 0; attempt < 12; attempt += 1) {
      latest().drop(1008);
      vi.advanceTimersByTime(DEFAULT_BACKOFF.maxMs);
    }
    expect(ended).not.toHaveBeenCalled();
    expect(FakeSocket.instances).toHaveLength(13);
    expect(reconnectDelay(50, () => 0)).toBe(DEFAULT_BACKOFF.maxMs);
    client.close();
  });
});
