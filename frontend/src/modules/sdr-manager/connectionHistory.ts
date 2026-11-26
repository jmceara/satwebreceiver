// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { SdrDevice, SdrDeviceList, StandardStateName } from '../../api/types';

/** How many connection events are kept per receiver: the newest ones. */
export const HISTORY_LIMIT = 20;

/** What a receiver was doing at one moment, as the device list said it. */
export interface ConnectionMoment {
  /** `notDetected` for a configured receiver the list no longer has. */
  readonly lifecycle: string;
  readonly state: StandardStateName | null;
  readonly attempt: number;
  readonly reason: string | null;
}

export interface ConnectionEvent {
  readonly id: string;
  /** ISO 8601. */
  readonly time: string;
  readonly moment: ConnectionMoment;
}

export type ConnectionHistory = Readonly<Record<string, readonly ConnectionEvent[]>>;

export function momentOf(device: SdrDevice): ConnectionMoment {
  const { availability } = device;
  return {
    lifecycle: !device.detected && device.remote == null ? 'notDetected' : (availability.lifecycle ?? availability.state),
    state: availability.standardState,
    attempt: device.remote?.attempt ?? 0,
    reason: availability.reason?.code ?? device.remote?.unreachable?.code ?? null,
  };
}

const same = (a: ConnectionMoment, b: ConnectionMoment) =>
  a.lifecycle === b.lifecycle && a.state === b.state && a.attempt === b.attempt && a.reason === b.reason;

/**
 * The events of one list against the moments seen before it: a receiver whose life cycle, state,
 * reconnection attempt or reason changed gets an event; one that left the list gets *not detected*.
 * The first list is the starting point and adds nothing.
 */
export function nextHistory(
  history: ConnectionHistory,
  last: Readonly<Record<string, ConnectionMoment>> | null,
  list: SdrDeviceList,
  now: Date,
): { readonly history: ConnectionHistory; readonly moments: Readonly<Record<string, ConnectionMoment>> } {
  const moments: Record<string, ConnectionMoment> = Object.fromEntries(list.devices.map((device) => [device.id, momentOf(device)]));
  if (last === null) return { history, moments };
  const next: Record<string, readonly ConnectionEvent[]> = { ...history };
  const add = (id: string, moment: ConnectionMoment) => {
    const events = next[id] ?? [];
    const event = { id: `${id}-${String(now.getTime())}-${String(events.length)}`, time: now.toISOString(), moment };
    next[id] = [...events, event].slice(-HISTORY_LIMIT);
  };
  for (const [id, moment] of Object.entries(moments)) {
    const before = last[id];
    if (before === undefined || !same(before, moment)) add(id, moment);
  }
  for (const id of Object.keys(last)) {
    if (moments[id] === undefined && last[id]?.lifecycle !== 'notDetected') {
      add(id, { lifecycle: 'notDetected', state: null, attempt: 0, reason: null });
    }
  }
  return { history: next, moments };
}

/**
 * The connection events of the receivers seen while the screen is open (task 327): the device list
 * and its channel are the only source, the station keeps no history of its own, so nothing older
 * than the page is shown.
 */
export function useConnectionHistory(list: SdrDeviceList | null): ConnectionHistory {
  const [state, setState] = useState<{
    readonly list: SdrDeviceList | null;
    readonly moments: Readonly<Record<string, ConnectionMoment>> | null;
    readonly history: ConnectionHistory;
  }>({ list: null, moments: null, history: {} });
  if (list !== null && list !== state.list) {
    const next = nextHistory(state.history, state.moments, list, new Date());
    setState({ list, moments: next.moments, history: next.history });
  }
  return state.history;
}
