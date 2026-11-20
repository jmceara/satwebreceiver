// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { CATALOGS } from '../../i18n/catalog';
import { FIELD_MODES, fieldMode, fieldShown, PANEL_MODES, SECTION_MODES, sectionMode, sectionShown } from './registry';

/** The sections and options the server describes (`tests/data/api/config-schema.json`, checked by its contract test). */
const SECTIONS: readonly string[] = schemaSample.sections;
const KEYS: readonly string[] = schemaSample.fields.map((field) => field.key);

describe('the mode registry', () => {
  it('gives every section of the server, and the simple setup, an explicit mode', () => {
    for (const section of [...SECTIONS, 'reception']) {
      expect(Object.hasOwn(SECTION_MODES, section), section).toBe(true);
    }
    // No stale entry: the registry lists the sections of the server and the simple setup only.
    expect(Object.keys(SECTION_MODES).sort()).toEqual([...SECTIONS, 'reception'].sort());
  });

  it('gives every option of a simple section an explicit mode', () => {
    const simpleSections = Object.entries(SECTION_MODES)
      .filter(([, mode]) => mode === 'simple')
      .map(([section]) => section);
    const listed = FIELD_MODES as Readonly<Record<string, Readonly<Record<string, string>>>>;
    for (const key of KEYS) {
      const [section = '', option = ''] = key.split('.');
      if (!simpleSections.includes(section)) continue;
      expect(listed[section]?.[option], key).toMatch(/^(simple|advanced)$/);
    }
    // And lists no option the server does not describe.
    for (const [section, options] of Object.entries(listed)) {
      for (const option of Object.keys(options)) expect(KEYS, `${section}.${option}`).toContain(`${section}.${option}`);
    }
  });

  it('names every section in both languages', () => {
    for (const section of Object.keys(SECTION_MODES)) {
      expect(CATALOGS.en.has(`configuration.section.${section}`), section).toBe(true);
      expect(CATALOGS['pt-BR'].has(`configuration.section.${section}`), section).toBe(true);
    }
  });

  it('classifies the sections as recorded in docs/frontend/simple-forms.md', () => {
    expect(Object.keys(SECTION_MODES).filter((section) => SECTION_MODES[section as keyof typeof SECTION_MODES] === 'simple')).toEqual([
      'general',
      'interface',
      'reception',
      'storage',
      'images',
    ]);
    expect(PANEL_MODES).toEqual({ interfaceMode: 'simple', retention: 'advanced', retentionSimple: 'simple', enhancedProducts: 'simple', mapLayers: 'simple', mapGridStep: 'advanced', processingHistory: 'advanced' });
  });

  it('reads an option by its key, an unknown section or option as advanced', () => {
    expect(fieldMode('storage.productsDir')).toBe('simple');
    expect(fieldMode('storage.minFreeMib')).toBe('simple');
    expect(fieldMode('storage.retentionIntervalMinutes')).toBe('advanced');
    expect(fieldMode('images.enhancedProducts')).toBe('simple');
    expect(fieldMode('images.colourFalseColour')).toBe('advanced');
    expect(fieldMode('images.jpegQuality')).toBe('advanced');
    expect(fieldMode('interface.language')).toBe('simple');
    // General is listed in the Simple mode for the mode switch; its options stay advanced.
    expect(sectionShown('simple', 'general')).toBe(true);
    expect(fieldShown('simple', 'general.dataDir')).toBe(false);
    expect(fieldShown('advanced', 'general.dataDir')).toBe(true);
    // An option of an advanced section is advanced with it.
    expect(fieldMode('network.port')).toBe('advanced');
    expect(fieldMode('storage.somethingNew')).toBe('advanced');
    expect(sectionMode('somethingNew')).toBe('advanced');
    expect(fieldShown('simple', 'images.jpegQuality')).toBe(false);
    expect(fieldShown('advanced', 'images.jpegQuality')).toBe(true);
    expect(sectionShown('simple', 'sdr')).toBe(false);
    expect(sectionShown('simple', 'reception')).toBe(true);
    expect(sectionShown('advanced', 'reception')).toBe(true);
  });
});
