// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { createApiClient } from './client';
import { isAlignmentAssistant, isAlignmentAssistantCleared } from './guards';

const urlOf = (input: unknown) => (typeof input === 'string' ? input : '');
const bodyOf = (body: unknown) => (typeof body === 'string' ? body : '');

const SESSION = { startedAt: '2026-11-20T10:00:00Z', updatedAt: '2026-11-20T10:05:00Z', step: 4, satellite: 'goes-19', completedAt: null };

function clientAnswering(body: unknown) {
  const fetchMock = vi.fn<typeof fetch>(() =>
    Promise.resolve(new Response(JSON.stringify(body), { status: 200, headers: { 'Content-Type': 'application/json' } })),
  );
  return { client: createApiClient({ fetch: fetchMock }), fetchMock };
}

describe('the alignment assistant answers', () => {
  it('accepts a session, with or without a satellite or a completion, and no session', () => {
    expect(isAlignmentAssistant({ session: null })).toBe(true);
    expect(isAlignmentAssistant({ session: SESSION })).toBe(true);
    expect(isAlignmentAssistant({ session: { ...SESSION, satellite: null, completedAt: '2026-11-20T11:00:00Z' } })).toBe(true);
  });

  it('refuses a body that is not the contract', () => {
    expect(isAlignmentAssistant({})).toBe(false);
    expect(isAlignmentAssistant({ session: { ...SESSION, step: 'four' } })).toBe(false);
    expect(isAlignmentAssistant({ session: { ...SESSION, startedAt: 1 } })).toBe(false);
    expect(isAlignmentAssistant(null)).toBe(false);
    expect(isAlignmentAssistantCleared({ cleared: true })).toBe(true);
    expect(isAlignmentAssistantCleared({ cleared: 'yes' })).toBe(false);
  });
});

describe('the alignment assistant requests', () => {
  it('reads the session', async () => {
    const { client, fetchMock } = clientAnswering({ session: SESSION });
    await expect(client.getAlignmentAssistant()).resolves.toEqual({ session: SESSION });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(urlOf(url)).toBe('/api/v1/antenna/alignment/assistant');
    expect(init?.method ?? 'GET').toBe('GET');
  });

  it('puts the step and the satellite, and nothing else', async () => {
    const { client, fetchMock } = clientAnswering({ session: SESSION });
    await client.putAlignmentAssistant({ step: 4, satellite: 'goes-19', completed: false });
    const [url, init] = fetchMock.mock.calls[0] ?? [];
    expect(urlOf(url)).toBe('/api/v1/antenna/alignment/assistant');
    expect(init?.method).toBe('PUT');
    expect(JSON.parse(bodyOf(init?.body))).toEqual({ step: 4, satellite: 'goes-19', completed: false });
  });

  it('clears the session', async () => {
    const { client, fetchMock } = clientAnswering({ cleared: true });
    await expect(client.clearAlignmentAssistant()).resolves.toEqual({ cleared: true });
    expect(fetchMock.mock.calls[0]?.[1]?.method).toBe('DELETE');
  });

  it('refuses an answer that is not the contract', async () => {
    const { client } = clientAnswering({ session: { step: 'x' } });
    await expect(client.getAlignmentAssistant()).rejects.toThrow();
  });
});
