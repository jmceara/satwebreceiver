// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { SdrDevice, SdrDeviceList } from '../../api/types';
import { HISTORY_LIMIT, nextHistory, type ConnectionHistory } from './connectionHistory';

function device(id: string, lifecycle: string, extra: Partial<SdrDevice> = {}): SdrDevice {
  return {
    id,
    driver: 'rtlsdr',
    manufacturer: null,
    model: null,
    serial: '****0042',
    firmware: null,
    simulated: false,
    stableIdentifier: true,
    detected: true,
    configured: true,
    availability: { state: 'free', lifecycle, standardState: 'Available', reason: null, owner: null },
    capabilities: 'live',
    ...extra,
  };
}

const list = (...devices: SdrDevice[]): SdrDeviceList => ({ revision: 1, lastScan: null, scanIntervalSeconds: 3, devices, drivers: [] });
const at = (seconds: number) => new Date(Date.UTC(2026, 10, 26, 12, 0, seconds));

describe('the connection history seen by the screen', () => {
  it('starts from the first list and records each change after it', () => {
    let state = nextHistory({}, null, list(device('a', 'detected')), at(0));
    expect(state.history).toEqual({});
    state = nextHistory(state.history, state.moments, list(device('a', 'connected')), at(1));
    state = nextHistory(state.history, state.moments, list(device('a', 'connected')), at(2));
    expect(state.history['a']?.map((event) => event.moment.lifecycle)).toEqual(['connected']);
    expect(state.history['a']?.[0]?.time).toBe('2026-11-26T12:00:01.000Z');
  });

  it('records a new reconnection attempt and a receiver that left the list', () => {
    const reconnecting = (attempt: number) =>
      device('r', 'reconnecting', {
        availability: { state: 'owned', lifecycle: 'reconnecting', standardState: 'Warning', reason: { code: 'sdr.connection_refused', message: '' }, owner: null },
        remote: { sourceId: 'r', name: 'R', protocol: 'rtltcp', host: 'h', port: 1, driverState: 'Available', driverReason: null, unreachable: null, server: null, attempt, nextAttemptInMs: 1000 },
      });
    let state = nextHistory({}, null, list(reconnecting(1)), at(0));
    state = nextHistory(state.history, state.moments, list(reconnecting(2)), at(1));
    state = nextHistory(state.history, state.moments, list(), at(2));
    expect(state.history['r']?.map((event) => [event.moment.lifecycle, event.moment.attempt, event.moment.reason])).toEqual([
      ['reconnecting', 2, 'sdr.connection_refused'],
      ['notDetected', 0, null],
    ]);
  });

  it('keeps the newest events only', () => {
    let state: { history: ConnectionHistory; moments: Parameters<typeof nextHistory>[1] } = nextHistory({}, null, list(device('a', 'detected')), at(0));
    for (let second = 1; second <= HISTORY_LIMIT + 5; second += 1) {
      state = nextHistory(state.history, state.moments, list(device('a', second % 2 === 0 ? 'detected' : 'connected')), at(second));
    }
    expect(state.history['a']).toHaveLength(HISTORY_LIMIT);
  });
});
