// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, describe, expect, it } from 'vitest';

import { formatDateTime } from './format';
import { serverClock, serverOffsetMinutes, setServerTimeZone } from './serverClock';

const INSTANT = new Date('2026-11-11T14:05:09Z');

afterEach(() => {
  setServerTimeZone(null);
});

it('says the clock of the server beside a UTC time once its zone is known', () => {
  expect(formatDateTime('en', INSTANT, 'utc')).not.toContain('·');
  setServerTimeZone('America/Sao_Paulo');
  expect(formatDateTime('en', INSTANT, 'utc')).toMatch(/UTC · 11:05 GMT-3$/);
  expect(serverClock('en', '2026-11-11T01:00:00Z')).toBe('Nov 10, 22:00 GMT-3');
});

it('adds nothing for a zone that is UTC or that the browser does not know', () => {
  setServerTimeZone('Etc/UTC');
  expect(serverClock('en', INSTANT)).toBeNull();
  setServerTimeZone('Mars/Olympus');
  expect(serverClock('en', INSTANT)).toBeNull();
});

describe('serverOffsetMinutes', () => {
  it('counts the minutes east of UTC, and is unknown without the zone', () => {
    setServerTimeZone(null);
    expect(serverOffsetMinutes('2026-11-14T01:00:00Z')).toBeNull();
    setServerTimeZone('America/Sao_Paulo');
    expect(serverOffsetMinutes('2026-11-14T01:00:00Z')).toBe(-180);
    setServerTimeZone(null);
  });
});
