// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { annotateStep, getLegend, hasBand, isColourVersion, isEnhancementList, isLegendAnswer, isOperationList, isSavedEnhancement } from './enhancement';

const version = (changes: Record<string, unknown> = {}) => ({
  id: 'ab'.repeat(16),
  kind: 'enhanced',
  widthPx: 120,
  heightPx: 80,
  bitDepth: 8,
  channels: 1,
  sizeBytes: 1_000,
  createdAt: '2026-11-18T10:00:00.000Z',
  fileName: 'goes-19_derived-enhanced.png',
  checksum: 'f'.repeat(64),
  checksumAlgorithm: 'sha256',
  chain: [{ id: 'invert', version: 1, parameters: {} }],
  digest: 'abcd1234',
  available: true,
  ...changes,
});

describe('the channels of a stored version (task 251)', () => {
  it('are 1, 3 or 4 in the list and in the answer of a save', () => {
    for (const channels of [1, 3, 4]) {
      expect(isEnhancementList({ items: [version({ channels })], maxVersions: 100 })).toBe(true);
      expect(isSavedEnhancement({ created: true, version: version({ channels }) })).toBe(true);
    }
  });

  it('are refused when they are another number, not a number or missing', () => {
    for (const channels of [0, 2, 5, -1, 3.5, '3', null, undefined]) {
      expect(isEnhancementList({ items: [version({ channels })], maxVersions: 100 })).toBe(false);
      expect(isSavedEnhancement({ created: false, version: version({ channels }) })).toBe(false);
    }
  });

  it('tell a colour version from a grayscale one', () => {
    expect(isColourVersion({ channels: 1 })).toBe(false);
    expect(isColourVersion({ channels: 3 })).toBe(true);
    expect(isColourVersion({ channels: 4 })).toBe(true);
  });
});

describe('the legend (task 248)', () => {
  const answer = {
    colour: true,
    facts: { satellite: 'goes-19' },
    legend: {
      unit: 'K',
      kelvin: true,
      stops: [{ position: 0, color: '#ffffff', alpha: 255 }],
      ticks: [{ text: '238', celsius: '-35', position: 0.4, hardStep: true }],
    },
  };

  it('accepts the answer with a legend, with none, and refuses a damaged one', () => {
    expect(isLegendAnswer(answer)).toBe(true);
    expect(isLegendAnswer({ ...answer, legend: null })).toBe(true);
    expect(isLegendAnswer({ ...answer, facts: { satellite: 3 } })).toBe(false);
    expect(isLegendAnswer({ ...answer, legend: { ...answer.legend, ticks: [{ text: 1 }] } })).toBe(false);
    expect(isLegendAnswer({ facts: {}, legend: null })).toBe(false);
  });

  it('asks the chain and the number of ticks of the original', async () => {
    const calls: { path: string; body: unknown }[] = [];
    const client = {
      request: (path: string, guard: (value: unknown) => boolean, options?: { body?: unknown }) => {
        calls.push({ path, body: options?.body });
        return Promise.resolve(answer).then((value) => (guard(value) ? value : Promise.reject(new Error('guard'))));
      },
    };
    const found = await getLegend(client as never, 'ab', [{ id: 'gradient', parameters: {} }], 5);
    expect(found.legend?.unit).toBe('K');
    expect(calls).toEqual([{ path: '/api/v1/products/ab/enhancements/legend', body: { chain: [{ id: 'gradient', parameters: {} }], maxTicks: 5 } }]);
  });

  it('knows the band step and builds it in the language of the interface', () => {
    expect(hasBand([{ id: 'gradient' }, { id: 'annotate' }])).toBe(true);
    expect(hasBand([{ id: 'gradient' }])).toBe(false);
    expect(annotateStep('pt-BR').parameters).toEqual({ position: 'bottom', legend: true, caption: true, language: 'pt-BR' });
    expect(annotateStep('fr').parameters['language']).toBe('en');
  });

  it('lets an operation take a gray or a colour image', () => {
    const operation = { id: 'annotate', version: 1, bitDepth: 'preserved', channels: 'any', parameters: [] };
    expect(isOperationList({ operations: [operation], maxSteps: 16, minPreviewSide: 64, maxPreviewSide: 2048 })).toBe(true);
    expect(isOperationList({ operations: [{ ...operation, channels: 'rgb' }], maxSteps: 16, minPreviewSide: 64, maxPreviewSide: 2048 })).toBe(false);
  });
});
