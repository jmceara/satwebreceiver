// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import { deleteDerivedVersion, getProcessingHistory, isProcessingHistory, reapplyProcessing } from './processing';

const entry = {
  id: 'v'.repeat(32),
  kind: 'chain',
  chain: [{ id: 'levels', version: 1, parameters: { blackPoint: 0 } }],
  createdAt: '2026-11-19T10:00:00Z',
  softwareVersion: '0.1.0',
  parents: [{ id: 'p'.repeat(32), available: true }],
  reapplicable: true,
};

describe('processing history API', () => {
  it('reads a history and refuses a malformed one', () => {
    expect(isProcessingHistory({ items: [entry] })).toBe(true);
    expect(isProcessingHistory({ items: [{ ...entry, kind: 'other' }] })).toBe(false);
    expect(isProcessingHistory({ items: [{ ...entry, chain: [{ id: 'x' }] }] })).toBe(false);
    expect(isProcessingHistory({ items: [{ ...entry, parents: [{ id: 'p' }] }] })).toBe(false);
  });

  it('asks the three resources by their addresses', async () => {
    const request = vi.fn(() => Promise.resolve(null));
    await getProcessingHistory({ request } as never, 'a/b');
    await reapplyProcessing({ request } as never, 'target', 'version');
    await deleteDerivedVersion({ request } as never, 'target', 'version');
    const calls = request.mock.calls as unknown as [string, unknown, { method?: string }?][];
    expect(calls[0]?.[0]).toBe('/api/v1/products/a%2Fb/processing');
    expect(calls[1]?.[0]).toBe('/api/v1/products/target/processing/version/reapply');
    expect(calls[1]?.[2]?.method).toBe('POST');
    expect(calls[2]?.[0]).toBe('/api/v1/products/target/enhancements/version');
    expect(calls[2]?.[2]?.method).toBe('DELETE');
  });
});
