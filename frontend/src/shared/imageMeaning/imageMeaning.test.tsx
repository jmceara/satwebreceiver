// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import rulesSource from '../../../../crates/swr-config/src/schema/enhancement.rs?raw';
import tablesSource from '../../../../crates/swr-image-proc/src/catalog/mod.rs?raw';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { EXPLAINED_RULES, ImageMeaning, MEANINGS, meaningOf, type Meaning } from './index';

const known = (id: string, otherTable = false) => ({ kind: 'known', id, otherTable });
const gradient = (preset: string) => [{ id: 'gradient', parameters: { preset } }];
const lookup = (table: string) => ({ schema: 1, merge: { kind: 'lookup2d', table, curve: null } });

describe('what a coloured image is about', () => {
  it('knows every colour table of the program that has physical values', () => {
    const source = /GRADIENT_PRESETS: &\[&str\] = &\[([^\]]*)\]/.exec(tablesSource)?.[1] ?? '';
    const presets = [...source.matchAll(/"([^"]+)"/g)].map((match) => match[1] ?? '');
    expect(presets.length).toBeGreaterThan(10);
    for (const preset of presets) expect(meaningOf({ chain: gradient(preset) })?.kind, preset).toBe('known');
    expect(meaningOf({ chain: gradient('custom') })).toEqual({ kind: 'channel' });
  });

  it('knows every built-in rule', () => {
    const source = rulesSource;
    const count = /assert_eq!\(rules\.len\(\), (\d+)\)/.exec(source)?.[1];
    expect(EXPLAINED_RULES).toHaveLength(Number(count));
    for (const rule of EXPLAINED_RULES.filter((id) => !/^(ch\d\d-enhanced|l2-)/.test(id))) expect(source).toContain(`"${rule}"`);
  });

  it('trusts the recipe over the name of the rule, because a built-in rule can be edited', () => {
    expect(meaningOf({ rule: 'ch13-enhanced', chain: gradient('goestools-ir') })).toEqual(known('infrared'));
    expect(meaningOf({ rule: 'ch13-enhanced', chain: gradient('satdump-ir') })).toEqual(known('infrared', true));
    expect(meaningOf({ rule: 'ch13-enhanced', chain: [{ id: 'colormap', parameters: { preset: 'viridis' } }] })).toEqual({ kind: 'channel' });
    expect(meaningOf({ rule: 'fc', recipe: lookup('usradioguy-night') })).toEqual(known('falseColourNight'));
    expect(meaningOf({ rule: 'fc' })).toEqual(known('falseColour'));
    expect(meaningOf({ rule: 'mine' })).toBeNull();
    expect(meaningOf({})).toBeNull();
  });

  it('tells the recipes of several channels apart', () => {
    expect(meaningOf({ recipe: { merge: { kind: 'geocolor', table: 'usradioguy-day-night' } } })).toEqual(known('geoColor'));
    expect(meaningOf({ recipe: { merge: { kind: 'geocolor', fusion: { strength: 75 } } } })).toEqual(known('geoFusion'));
    expect(meaningOf({ recipe: { merge: { kind: 'rgb' } } })).toEqual({ kind: 'composition' });
    const composite = (type: string, preset: string) => ({ base: { composition: lookup('wxstar') }, top: { channel: '13', chain: gradient(preset) }, mode: { type } });
    expect(meaningOf({ recipe: composite('blend', 'goestools-ir') })).toEqual(known('falseColourTops'));
    expect(meaningOf({ recipe: composite('dayNight', 'satdump-ir') })).toEqual(known('dayNight'));
    expect(meaningOf({ recipe: composite('blend', 'goestools-wv') })).toEqual({ kind: 'composition' });
  });
});

describe('the text below the image', () => {
  const draw = (meaning: Meaning | null, channel?: { name: string; shows: string; uses: string }, language: 'en' | 'pt-BR' = 'en') =>
    render(
      <TestProviders language={language}>
        <ImageMeaning meaning={meaning} channel={channel} />
      </TestProviders>,
    );

  it('says what it shows, what the colours say and what it is for, in both languages', async () => {
    const { container, unmount } = draw(meaningOf({ rule: 'ch13-enhanced' }));
    expect(screen.getByRole('region', { name: 'Temperature of the cloud tops' })).toHaveTextContent('What the colours say');
    expect(await accessibilityViolations(container)).toEqual([]);
    unmount();
    draw(meaningOf({ rule: 'l2-sst' }), undefined, 'pt-BR');
    expect(screen.getByRole('region', { name: 'Temperatura da superfície do mar' })).toHaveTextContent('Para que serve');
  });

  it('has three texts for every meaning', () => {
    for (const id of MEANINGS) {
      const { container, unmount } = draw({ kind: 'known', id });
      const texts = [...container.querySelectorAll('dd')].map((part) => part.textContent);
      expect(texts, id).toHaveLength(3);
      for (const text of texts) expect(text, id).not.toMatch(/imageMeaning|^$/);
      unmount();
    }
  });

  it('never gives the figures of a table for the colours of another one', () => {
    draw(meaningOf({ chain: gradient('satdump-ir') }));
    const text = screen.getByRole('region', { name: 'Temperature of the cloud tops' });
    expect(text).toHaveTextContent('The legend');
    expect(text).not.toHaveTextContent('°C');
  });

  it('uses the words of the channel for colours that are not built in, and says nothing without them', () => {
    const { container, unmount } = draw({ kind: 'channel' });
    expect(container.querySelector('.image-meaning')).toBeNull();
    unmount();
    draw({ kind: 'channel' }, { name: 'Channel 13', shows: 'Clouds', uses: 'Storms' });
    expect(screen.getByRole('region', { name: 'Channel 13' })).toHaveTextContent('Storms');
  });
});
