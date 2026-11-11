// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { isConfigSchema } from '../../api/guards';
import type { ConfigField } from '../../api/types';
import { fromDraft, toDraft } from './fieldModel';

function field(key: string, type: 'satelliteSelection' | 'satelliteFrequencyOverrides'): ConfigField {
  return {
    key,
    kind: { type },
    default: {},
    minimum: null,
    maximum: null,
    maxLength: null,
    maxItems: 64,
    unit: null,
    restartRequired: false,
    affectsReception: true,
    environment: null,
    descriptionKey: `config.${key}`,
    secret: false,
  };
}

const SELECTION = field('satellites.selection', 'satelliteSelection');
const FREQUENCIES = field('satellites.frequencyOverrides', 'satelliteFrequencyOverrides');

describe('the satellite options of the configuration', () => {
  it('are written as one key=value line per entry', () => {
    expect(toDraft(SELECTION, { default: 'sat-1', second: 'sat-2' })).toBe('default=sat-1\nsecond=sat-2');
    expect(toDraft(FREQUENCIES, { 'sat-1/main': 1700000000 })).toBe('sat-1/main=1700000000');
    expect(toDraft(SELECTION, undefined)).toBe('');
  });

  it('are read back as text values and whole numbers of hertz', () => {
    expect(fromDraft(SELECTION, 'default=sat-1\n\n second = sat-2 ')).toEqual({
      ok: true,
      value: { default: 'sat-1', second: 'sat-2' },
    });
    expect(fromDraft(FREQUENCIES, 'sat-1/main=1700000000')).toEqual({
      ok: true,
      value: { 'sat-1/main': 1700000000 },
    });
    expect(fromDraft(SELECTION, '')).toEqual({ ok: true, value: {} });
  });

  it('refuse a line without a name or a value of the wrong shape', () => {
    expect(fromDraft(SELECTION, 'default')).toEqual({ ok: false, reason: 'badSelection' });
    expect(fromDraft(SELECTION, 'default=')).toEqual({ ok: false, reason: 'badSelection' });
    expect(fromDraft(SELECTION, '=sat-1')).toEqual({ ok: false, reason: 'badSelection' });
    expect(fromDraft(FREQUENCIES, 'sat-1/main=1.7e9')).toEqual({ ok: false, reason: 'badFrequency' });
    expect(fromDraft(FREQUENCIES, 'sat-1/main')).toEqual({ ok: false, reason: 'badFrequency' });
  });

  it('are accepted by the schema guard', () => {
    expect(isConfigSchema({ schemaVersion: 1, sections: ['satellites'], fields: [SELECTION, FREQUENCIES] })).toBe(true);
  });
});
