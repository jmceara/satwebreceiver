// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { UiPreferencesAnswer, UiPreferencesClient, UiPreferencesSaved } from '../../api/uiPreferences';
import { COPY_KEY, readCopy } from './browserCopy';
import { effectiveOf, sanitize, sanitizeDefaults, type UiPreferences } from './model';
import { PreferencesService, SEND_DELAY_MS, applyPending } from './service';

const DEFAULTS = { dashboardStyle: 'clean-analytics', dashboardPreset: 'owner', theme: 'dark', density: 'style', menuVariant: 'analytics' };

function document_(extra: Record<string, unknown> = {}): UiPreferences {
  return { schemaVersion: 1, ...extra };
}

/** A server that keeps one document and answers like the API of task 407. */
function fakeServer(initial: { revision: number | null; preferences: UiPreferences | null }) {
  const server = {
    revision: initial.revision,
    preferences: initial.preferences,
    puts: [] as { document: UiPreferences; revision: number }[],
    failNext: null as Error | null,
    staleNext: 0,
    reads: 0,
  };
  const client: UiPreferencesClient = {
    getUiPreferences: () => {
      server.reads += 1;
      if (server.failNext !== null) {
        const error = server.failNext;
        server.failNext = null;
        return Promise.reject(error);
      }
      const answer: UiPreferencesAnswer = {
        revision: server.revision,
        updatedAt: null,
        preferences: server.preferences as unknown as Record<string, unknown> | null,
        defaults: DEFAULTS,
      };
      return Promise.resolve(answer);
    },
    saveUiPreferences: (document, revision) => {
      server.puts.push({ document: document as UiPreferences, revision });
      if (server.failNext !== null) {
        const error = server.failNext;
        server.failNext = null;
        return Promise.reject(error);
      }
      if (server.staleNext > 0 || revision !== server.revision) {
        server.staleNext = Math.max(0, server.staleNext - 1);
        return Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'preferences.stale_revision',
            message: 'stale',
            status: 409,
            body: { error: { code: 'preferences.stale_revision' }, revision: server.revision, preferences: server.preferences },
          }),
        );
      }
      server.revision = revision + 1;
      server.preferences = document as UiPreferences;
      const saved: UiPreferencesSaved = { revision: server.revision, updatedAt: 'now' };
      return Promise.resolve(saved);
    },
  };
  return { server, client };
}

function service(client: UiPreferencesClient) {
  return new PreferencesService({ client, sendDelayMs: SEND_DELAY_MS, retryDelayMs: 30_000 });
}

beforeEach(() => {
  window.localStorage.clear();
  delete document.documentElement.dataset['theme'];
  vi.useFakeTimers();
});

afterEach(() => {
  vi.useRealTimers();
  vi.restoreAllMocks();
});

describe('the document and the effective values', () => {
  it('keeps what the interface understands and drops the rest', () => {
    expect(sanitize({ schemaVersion: 2 })).toBeNull();
    expect(sanitize('x')).toBeNull();
    const kept = sanitize({
      schemaVersion: 1,
      dashboardStyle: 'mission-control',
      theme: 'sepia',
      density: null,
      menuVariant: 'classic',
      color: 'red',
      menu: { pins: ['logs', 'logs', '<b>'], collapsed: true, extra: 1 },
      dashboards: { 'mission-control': { pages: {} }, bogus: {} },
    });
    expect(kept).toEqual({
      schemaVersion: 1,
      dashboardStyle: 'mission-control',
      density: null,
      menuVariant: 'classic',
      menu: { pins: ['logs'], collapsed: true },
      dashboards: { 'mission-control': { pages: {} } },
    });
    expect(sanitizeDefaults({ dashboardStyle: 'a' })).toBeNull();
    expect(sanitizeDefaults(DEFAULTS)).toEqual(DEFAULTS);
  });

  it('takes the person first, then the station, then the built-in value', () => {
    expect(effectiveOf(null, null)).toEqual({
      dashboardStyle: 'widgets-story',
      theme: 'light',
      density: null,
      menuVariant: 'story',
      dashboardPreset: 'owner',
    });
    const station = effectiveOf(null, DEFAULTS);
    expect([station.dashboardStyle, station.theme, station.menuVariant]).toEqual(['clean-analytics', 'dark', 'analytics']);
    const own = effectiveOf(document_({ theme: 'light', menuVariant: null, density: 'compact' }), DEFAULTS);
    expect([own.theme, own.menuVariant, own.density]).toEqual(['light', 'analytics', 'compact']);
    // An explicit theme of the browser counts before the station's, never before the person's.
    expect(effectiveOf(null, DEFAULTS, 'light').theme).toBe('light');
    expect(effectiveOf(document_({ theme: 'dark' }), DEFAULTS, 'light').theme).toBe('dark');
  });

  it('lays the changes made here over the document of the server key by key', () => {
    const server = document_({ theme: 'dark', density: 'compact', dashboards: { 'signal-chain': { a: 1 }, 'mission-control': { b: 2 } } });
    const mine = document_({ theme: 'light', dashboards: { 'mission-control': { b: 3 } } });
    const merged = applyPending(server, mine, ['theme', 'dashboards.mission-control']);
    expect(merged).toEqual(document_({ theme: 'light', density: 'compact', dashboards: { 'signal-chain': { a: 1 }, 'mission-control': { b: 3 } } }));
  });
});

describe('the first paint and the fallback order', () => {
  it('starts from the browser copy, with no flash of the wrong theme', () => {
    window.localStorage.setItem(
      COPY_KEY,
      JSON.stringify({
        user: 'ana',
        revision: 4,
        document: { schemaVersion: 1, theme: 'dark' },
        defaults: null,
        pending: [],
        legacyTheme: null,
        effective: { theme: 'dark', dashboardStyle: 'widgets-story', density: null, menuVariant: 'story' },
      }),
    );
    const { client } = fakeServer({ revision: null, preferences: null });
    const created = service(client);
    // Before any answer of the server the page already has the theme.
    expect(document.documentElement.dataset['theme']).toBe('dark');
    expect(created.getSnapshot().effective.theme).toBe('dark');
  });

  it('ignores a damaged copy', () => {
    window.localStorage.setItem(COPY_KEY, '{not json');
    expect(readCopy()).toBeNull();
    window.localStorage.setItem(COPY_KEY, JSON.stringify({ effective: { theme: 'purple' } }));
    expect(readCopy()).toBeNull();
    const { client } = fakeServer({ revision: null, preferences: null });
    expect(service(client).getSnapshot().effective.theme).toBe('light');
  });

  it('counts an explicit theme of the browser until the person chooses one', async () => {
    window.localStorage.setItem('swr.theme', 'dark');
    const { client, server } = fakeServer({ revision: 0, preferences: null });
    const created = service(client);
    expect(created.getSnapshot().effective.theme).toBe('dark');
    await created.attach('ana');
    // The server has no choice: the browser's explicit theme still applies and nothing was sent.
    expect(created.getSnapshot().effective.theme).toBe('dark');
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS * 2);
    expect(server.puts).toEqual([]);
    created.update({ theme: 'light' });
    expect(created.getSnapshot().effective.theme).toBe('light');
    expect(document.documentElement.dataset['theme']).toBe('light');
    expect(window.localStorage.getItem('swr.theme')).toBe('light');
  });

  it('follows the colour scheme of the device for system', () => {
    let dark = true;
    window.matchMedia = ((query: string) => ({
      media: query,
      get matches() {
        return dark;
      },
      addEventListener: () => undefined,
      removeEventListener: () => undefined,
    })) as unknown as typeof window.matchMedia;
    const { client } = fakeServer({ revision: null, preferences: null });
    const created = service(client);
    created.update({ theme: 'system' });
    expect(document.documentElement.dataset['theme']).toBe('dark');
    expect(window.localStorage.getItem('swr.theme')).toBe('dark');
    expect(readCopy()?.effective.theme).toBe('system');
    dark = false;
    created.update({ theme: 'system', density: 'compact' });
    expect(document.documentElement.dataset['theme']).toBe('light');
  });
});

describe('the server', () => {
  it('shows the station defaults while signed out and keeps changes in the browser', async () => {
    const { client, server } = fakeServer({ revision: null, preferences: null });
    const created = service(client);
    await created.attach(null);
    expect(created.getSnapshot().status).toBe('local');
    expect(created.getSnapshot().effective.dashboardStyle).toBe('clean-analytics');
    created.update({ density: 'compact' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS * 2);
    expect(server.puts).toEqual([]);
    expect(readCopy()?.pending).toEqual(['density']);
  });

  it('takes the document of the server after sign-in and sends nothing when nothing is pending', async () => {
    const { client, server } = fakeServer({ revision: 3, preferences: document_({ menuVariant: 'mission' }) });
    const created = service(client);
    await created.attach('ana');
    expect(created.getSnapshot().effective.menuVariant).toBe('mission');
    expect(created.getSnapshot().status).toBe('synced');
    expect(server.puts).toEqual([]);
  });

  it('sends a change made while signed out after the same user signs in, over the server document', async () => {
    const { client, server } = fakeServer({ revision: 2, preferences: document_({ theme: 'dark', density: 'compact' }) });
    const created = service(client);
    await created.attach(null);
    created.update({ menuVariant: 'classic' });
    await created.attach('ana');
    await vi.advanceTimersByTimeAsync(10);
    expect(server.puts).toHaveLength(1);
    expect(server.puts[0]?.revision).toBe(2);
    expect(server.preferences).toEqual(document_({ theme: 'dark', density: 'compact', menuVariant: 'classic' }));
    expect(created.getSnapshot().status).toBe('synced');
    expect(readCopy()?.pending).toEqual([]);
  });

  it('discards the copy of another user', async () => {
    const first = fakeServer({ revision: 1, preferences: document_({ theme: 'dark' }) });
    const created = service(first.client);
    await created.attach('ana');
    created.update({ menuVariant: 'classic' });
    // Ana's change is still waiting (debounce) when Bruno signs in on the same browser.
    first.server.preferences = document_({ density: 'compact' });
    first.server.revision = 7;
    await created.attach('bruno');
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS * 2);
    expect(created.getSnapshot().document).toEqual(document_({ density: 'compact' }));
    expect(first.server.puts).toEqual([]);
  });

  it('waits 2 s after the last change, sends the whole document once and clears what was sent', async () => {
    const { client, server } = fakeServer({ revision: 0, preferences: null });
    const created = service(client);
    await created.attach('ana');
    created.update({ theme: 'dark' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS - 100);
    created.update({ density: 'compact' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS - 100);
    expect(server.puts).toEqual([]);
    expect(created.getSnapshot().status).toBe('pending');
    await vi.advanceTimersByTimeAsync(200);
    expect(server.puts).toEqual([{ document: document_({ theme: 'dark', density: 'compact' }), revision: 0 }]);
    expect(created.getSnapshot().status).toBe('synced');
  });

  it('sends a layout at once with flush', async () => {
    const { client, server } = fakeServer({ revision: 1, preferences: document_() });
    const created = service(client);
    await created.attach('ana');
    created.update({ dashboards: { 'widgets-story': { pages: {} } } });
    await created.flush();
    expect(server.puts).toHaveLength(1);
    expect(server.revision).toBe(2);
  });

  it('keeps a change that was made while another one was on its way', async () => {
    const { client, server } = fakeServer({ revision: 0, preferences: null });
    const created = service(client);
    await created.attach('ana');
    created.update({ theme: 'dark' });
    const sending = created.flush();
    created.update({ density: 'compact' });
    await sending;
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS + 10);
    expect(server.preferences).toEqual(document_({ theme: 'dark', density: 'compact' }));
    expect(created.getSnapshot().status).toBe('synced');
  });

  it('joins key by key after a stale revision and sends once more', async () => {
    const { client, server } = fakeServer({ revision: 1, preferences: document_({ theme: 'dark' }) });
    const created = service(client);
    await created.attach('ana');
    // Another device saved a menu variant after this one read.
    server.preferences = document_({ theme: 'dark', menuVariant: 'signal' });
    server.revision = 2;
    created.update({ density: 'compact' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS + 10);
    expect(server.puts.map((put) => put.revision)).toEqual([1, 2]);
    expect(server.preferences).toEqual(document_({ theme: 'dark', menuVariant: 'signal', density: 'compact' }));
    expect(created.getSnapshot().status).toBe('synced');
  });

  it('asks the person after a second stale revision, and applies the answer', async () => {
    const { client, server } = fakeServer({ revision: 1, preferences: document_({ theme: 'dark' }) });
    const created = service(client);
    await created.attach('ana');
    server.preferences = document_({ theme: 'light' });
    server.revision = 2;
    server.staleNext = 2;
    created.update({ theme: 'dark' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS + 10);
    expect(created.getSnapshot().status).toBe('conflict');
    expect(created.getSnapshot().conflict?.theirs).toEqual(document_({ theme: 'light' }));
    await created.resolveConflict('mine');
    expect(created.getSnapshot().status).toBe('synced');
    expect(server.preferences).toEqual(document_({ theme: 'dark' }));

    server.preferences = document_({ theme: 'light' });
    server.revision = 9;
    server.staleNext = 2;
    created.update({ theme: 'dark' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS + 10);
    expect(created.getSnapshot().status).toBe('conflict');
    await created.resolveConflict('theirs');
    expect(created.getSnapshot().document).toEqual(document_({ theme: 'light' }));
    expect(created.getSnapshot().status).toBe('synced');
    expect(readCopy()?.pending).toEqual([]);
  });

  it('keeps the choices and tries again when the station cannot be reached', async () => {
    const { client, server } = fakeServer({ revision: 0, preferences: null });
    const created = service(client);
    await created.attach('ana');
    server.failNext = new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'down', status: null });
    created.update({ theme: 'dark' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS + 10);
    expect(created.getSnapshot().status).toBe('offline');
    expect(readCopy()?.pending).toEqual(['theme']);
    await vi.advanceTimersByTimeAsync(30_000 + 10);
    expect(created.getSnapshot().status).toBe('synced');
    expect(server.preferences).toEqual(document_({ theme: 'dark' }));
  });

  it('keeps the choices in the browser when the server refuses the document', async () => {
    const { client, server } = fakeServer({ revision: 0, preferences: null });
    const created = service(client);
    await created.attach('ana');
    server.failNext = new ApiClientError({ kind: 'api', code: 'preferences.invalid', message: 'no', status: 400 });
    created.update({ theme: 'dark' });
    await vi.advanceTimersByTimeAsync(SEND_DELAY_MS + 10);
    expect(created.getSnapshot().status).toBe('rejected');
    expect(created.getSnapshot().effective.theme).toBe('dark');
  });

  it('stays usable from the copy when the first read fails', async () => {
    const { client, server } = fakeServer({ revision: 0, preferences: null });
    const created = service(client);
    server.failNext = new ApiClientError({ kind: 'network', code: 'client.network_error', message: 'down', status: null });
    await created.attach('ana');
    expect(created.getSnapshot().status).toBe('offline');
    expect(created.getSnapshot().loaded).toBe(true);
    // The read is repeated later and the document of the server is taken once it answers.
    server.revision = 5;
    server.preferences = document_({ menuVariant: 'mission' });
    await vi.advanceTimersByTimeAsync(30_000 + 10);
    expect(server.reads).toBe(2);
    expect(created.getSnapshot().status).toBe('synced');
    expect(created.getSnapshot().effective.menuVariant).toBe('mission');
    expect(server.puts).toEqual([]);
  });
});
