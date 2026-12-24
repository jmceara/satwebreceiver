// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import schemaSample from '../../../../tests/data/api/config-schema.json';
import { CATALOGS } from '../../i18n/catalog';
import { FIELD_MODES, fieldMode, fieldShown, PANEL_MODES, SECTION_MODES, sectionMode, sectionShown, UNLISTED_SECTIONS } from './registry';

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

  it('lists every section in the Simple mode, the menu being the same in both modes (task 269)', () => {
    for (const section of Object.keys(SECTION_MODES)) {
      expect(sectionShown('simple', section), section).toBe(true);
      expect(sectionShown('advanced', section), section).toBe(true);
    }
  });

  it('gives every option of every section an explicit mode', () => {
    const listed = FIELD_MODES as Readonly<Record<string, Readonly<Record<string, string>>>>;
    for (const key of KEYS) {
      const [section = '', option = ''] = key.split('.');
      expect(listed[section]?.[option], key).toMatch(/^(simple|advanced)$/);
    }
    // And lists no option the server does not describe.
    for (const [section, options] of Object.entries(listed)) {
      for (const option of Object.keys(options)) expect(KEYS, `${section}.${option}`).toContain(`${section}.${option}`);
    }
  });

  it('names every listed section in both languages, and none of the sections the page does not list', () => {
    for (const section of Object.keys(SECTION_MODES).filter((name) => !UNLISTED_SECTIONS.includes(name))) {
      expect(CATALOGS.en.has(`configuration.section.${section}`), section).toBe(true);
      expect(CATALOGS['pt-BR'].has(`configuration.section.${section}`), section).toBe(true);
    }
    for (const section of UNLISTED_SECTIONS) {
      expect(Object.hasOwn(SECTION_MODES, section), section).toBe(true);
      expect(CATALOGS.en.has(`configuration.section.${section}`), section).toBe(false);
    }
  });

  it('classifies the sections and options as recorded in docs/frontend/simple-forms.md', () => {
    expect(Object.values(SECTION_MODES).every((mode) => mode === 'simple')).toBe(true);
    expect(Object.keys(FIELD_MODES).sort()).toEqual([...SECTIONS].sort());
    // Network: what a station behind a reverse proxy needs is simple, the TLS tuning is advanced.
    const simpleNetwork = Object.entries(FIELD_MODES.network).filter(([, mode]) => mode === 'simple').map(([option]) => option);
    expect(simpleNetwork.sort()).toEqual(['allowedHosts', 'listenAddress', 'port', 'trustedProxies']);
    expect(PANEL_MODES).toEqual({ interfaceMode: 'simple', layoutStyle: 'simple', retention: 'advanced', retentionSimple: 'simple', enhancedProducts: 'simple', publicGallery: 'simple', watermark: 'simple', mapLayers: 'simple', mapGridStep: 'advanced', processingHistory: 'advanced', metricsHistory: 'advanced' });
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
    expect(fieldMode('network.port')).toBe('simple');
    expect(fieldMode('network.certificateFile')).toBe('advanced');
    expect(fieldMode('database.sqliteFile')).toBe('advanced');
    expect(fieldMode('storage.somethingNew')).toBe('advanced');
    expect(sectionMode('somethingNew')).toBe('advanced');
    expect(fieldShown('simple', 'images.jpegQuality')).toBe(false);
    expect(fieldShown('advanced', 'images.jpegQuality')).toBe(true);
    expect(sectionShown('simple', 'sdr')).toBe(true);
    // The remote sources have no other place in the Simple mode (task 283 follow-up).
    expect(fieldShown('simple', 'sdr.remoteSources')).toBe(true);
    expect(fieldShown('simple', 'sdr.devices')).toBe(false);
    expect(fieldShown('simple', 'network.trustedProxies')).toBe(true);
    expect(fieldShown('simple', 'network.https')).toBe(false);
    expect(sectionShown('simple', 'reception')).toBe(true);
    expect(sectionShown('advanced', 'reception')).toBe(true);
  });
});
