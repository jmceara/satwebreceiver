// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import { CATALOGS, flatten } from './catalog';
import { DEFAULT_LANGUAGE, LANGUAGES } from './language';

const EN = CATALOGS.en;
const PT = CATALOGS['pt-BR'];

const placeholders = (text: string) => [...text.matchAll(/\{(\w+)\}/g)].map((match) => match[1]).sort();

describe('catalogs', () => {
  it('have the same key set in both languages', () => {
    expect([...PT.keys()].sort()).toEqual([...EN.keys()].sort());
  });

  it('have no empty text', () => {
    for (const language of LANGUAGES) {
      for (const [key, text] of CATALOGS[language]) {
        expect(text.trim(), `${language} ${key}`).not.toBe('');
      }
    }
  });

  it('use the same interpolation variables in both languages', () => {
    for (const [key, text] of EN) {
      expect(placeholders(PT.get(key) ?? ''), key).toEqual(placeholders(text));
    }
  });

  it('have a plural form set that ends in "other" for every plural key', () => {
    for (const language of LANGUAGES) {
      const catalog = CATALOGS[language];
      const bases = new Set([...catalog.keys()].filter((key) => /_(zero|one|two|few|many|other)$/.test(key)).map((key) => key.replace(/_[a-z]+$/, '')));
      for (const base of bases) {
        expect(catalog.has(`${base}_other`), `${language} ${base}`).toBe(true);
      }
    }
  });

  it('start from English as the default language', () => {
    expect(DEFAULT_LANGUAGE).toBe('en');
    expect(LANGUAGES).toEqual(['en', 'pt-BR']);
  });
});

describe('names that are the same in every language (ADR-001)', () => {
  const MODULES = [
    'Dashboard',
    'SDR Manager',
    'Spectrum Analyzer',
    'Antenna Alignment',
    'Reception History',
    'Reception Quality',
    'Satellite Manager',
    'Plugin Manager',
    'Pipeline Manager',
    'Latest Images',
    'Image Gallery',
    'Image Viewer',
    'Image Comparison',
    'Image Animation',
    'Product Catalog',
    'Image Enhancement',
    'System Monitor',
    'Logs',
    'Configuration',
    'Administration',
    'Retention Policies',
    'Enhanced Product Rules',
    'Alerts',
    'Text Search',
  ];
  const STATES = ['Available', 'Running', 'Stopped', 'Initializing', 'Warning', 'Error', 'Not Implemented', 'Unsupported'];

  const group = (catalog: ReadonlyMap<string, string>, prefix: string) =>
    [...catalog].filter(([key]) => key.startsWith(`${prefix}.`)).map(([, text]) => text);

  it('has the twenty-four module names, identical in both languages', () => {
    expect(group(EN, 'modules')).toEqual(MODULES);
    expect(group(PT, 'modules')).toEqual(MODULES);
  });

  it('has the eight standard states, identical in both languages', () => {
    expect(group(EN, 'states')).toEqual(STATES);
    expect(group(PT, 'states')).toEqual(STATES);
  });
});

describe('flatten', () => {
  it('turns nested objects into dot-separated keys and ignores non-text leaves', () => {
    const flat = flatten({ a: { b: 'x', c: { d: 'y' } }, e: 'z', n: 1, nothing: null });
    expect([...flat]).toEqual([
      ['a.b', 'x'],
      ['a.c.d', 'y'],
      ['e', 'z'],
    ]);
  });
});
