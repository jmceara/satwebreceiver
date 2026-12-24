// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  color,
  contrast,
  declaredTokens,
  mix,
  tokenValue,
  type Rgb,
  type ThemeName,
} from '../test/tokens';
import baseCss from './base.css?raw';

const componentCss = import.meta.glob<string>('./components/*.css', {
  query: '?raw',
  import: 'default',
  eager: true,
});

const THEMES: readonly ThemeName[] = ['light', 'dark'];

const ACCENTS = ['info', 'success', 'attention', 'identity', 'error'] as const;

/** Tokens that change with the theme: the dark rule must define each of them. */
const THEMED = [
  '--bg',
  '--surface',
  '--surface-2',
  '--surface-3',
  '--border',
  '--border-soft',
  '--text',
  '--text-muted',
  '--text-faint',
  ...ACCENTS.flatMap((role) => [`--acc-${role}`, `--acc-${role}-fg`]),
  '--acc-info-solid',
  '--acc-success-solid',
  '--acc-attention-solid',
  '--on-accent',
  '--overlay',
  '--shadow',
  '--shadow-lg',
  '--missing-fill',
  '--missing-line',
];

/** Tokens that are the same in both themes: the light rule defines them. */
const SHARED = [
  '--focus-ring',
  '--radius-sm',
  '--radius',
  '--radius-lg',
  '--radius-pill',
  ...[1, 2, 3, 4, 5, 6, 8, 10, 12].map((n) => `--space-${String(n)}`),
  '--font-display',
  '--font-body',
  '--font-mono',
  '--rail-width',
];

describe('tokens', () => {
  it('defines every themed token in both themes', () => {
    for (const name of THEMED) {
      expect(declaredTokens('light').has(name), `light ${name}`).toBe(true);
      expect(declaredTokens('dark').has(name), `dark ${name}`).toBe(true);
    }
  });

  it('defines every shared token', () => {
    for (const name of SHARED) {
      expect(declaredTokens('light').has(name), name).toBe(true);
    }
  });

  it('keeps the documented values (docs/frontend/design-system.md)', () => {
    const documented: Record<ThemeName, Record<string, string>> = {
      light: {
        '--bg': '#F4F6FA',
        '--surface': '#FFFFFF',
        '--surface-2': '#EEF1F6',
        '--surface-3': '#E4E8F0',
        '--border': '#DDE2EB',
        '--border-soft': '#E7EAF1',
        '--text': '#2A363B',
        '--text-muted': '#5B6472',
        '--text-faint': '#616A7B',
        '--acc-info': '#258CCD',
        '--acc-info-fg': '#1A6596',
        '--acc-success': '#17925F',
        '--acc-success-fg': '#0F6B43',
        '--acc-attention': '#A9720A',
        '--acc-attention-fg': '#7F5406',
        '--acc-identity': '#AE3A83',
        '--acc-identity-fg': '#8E2E6A',
        '--acc-error': '#C93348',
        '--acc-error-fg': '#A9283A',
        '--acc-info-solid': '#1D6EA2',
        '--acc-success-solid': '#0F6B43',
        '--acc-attention-solid': '#7F5406',
        '--on-accent': '#FFFFFF',
        '--missing-fill': '#CBD2DE',
        '--missing-line': '#5B6472',
      },
      dark: {
        '--bg': '#0B0E14',
        '--surface': '#12161F',
        '--surface-2': '#1B2130',
        '--surface-3': '#232B3D',
        '--border': '#262E3E',
        '--border-soft': '#1A2030',
        '--text': '#E8EBF1',
        '--text-muted': '#9BA3B7',
        '--text-faint': '#8189A0',
        '--acc-info': '#63A7DA',
        '--acc-info-fg': '#9CCBEE',
        '--acc-success': '#3ECF8E',
        '--acc-success-fg': '#7FE8B9',
        '--acc-attention': '#F0B22C',
        '--acc-attention-fg': '#F6C863',
        '--acc-identity': '#DD52A8',
        '--acc-identity-fg': '#EC8CC7',
        '--acc-error': '#F2596B',
        '--acc-error-fg': '#F68C99',
        '--acc-info-solid': '#63A7DA',
        '--acc-success-solid': '#3ECF8E',
        '--acc-attention-solid': '#F0B22C',
        '--on-accent': '#0A0D12',
        '--missing-fill': '#2C3548',
        '--missing-line': '#8B93A8',
      },
    };
    for (const theme of THEMES) {
      for (const [name, value] of Object.entries(documented[theme])) {
        expect(tokenValue(theme, name).toUpperCase(), `${theme} ${name}`).toBe(value);
      }
    }
    expect(tokenValue('light', '--space-4')).toBe('16px');
    expect(tokenValue('light', '--radius-lg')).toBe('16px');
    expect(tokenValue('light', '--rail-width')).toBe('264px');
  });
});

/** CSS text without comments. */
const strip = (css: string) => css.replace(/\/\*[\s\S]*?\*\//g, '');

describe('component styles', () => {
  const files = Object.entries(componentCss);

  it('exist for the components of the task', () => {
    const names = files.map(([path]) => path.split('/').pop());
    expect(names).toEqual(
      expect.arrayContaining([
        'alert.css',
        'badge.css',
        'buttons.css',
        'card.css',
        'form.css',
        'modal.css',
        'switch.css',
        'tabs.css',
      ]),
    );
  });

  it('use no raw color: only var(--token)', () => {
    const raw = /#[0-9a-f]{3,8}\b|\b(?:rgba?|hsla?|hwb|lab|lch|oklab|oklch)\(/i;
    for (const [path, css] of [...files, ['./base.css', baseCss] as const]) {
      expect(strip(css), path).not.toMatch(raw);
    }
  });

  it('use no raw spacing or radius (padding, margin, gap, border-radius), hairline offsets of 1-2 px aside', () => {
    const rawSpacing = /(?:^|[;{\s])(?:padding|margin|gap|row-gap|column-gap|border-radius)[a-z-]*\s*:[^;}]*\b(?:[3-9]|[1-9]\d+)(?:\.\d+)?px/;
    for (const [path, css] of [...files, ['./base.css', baseCss] as const]) {
      // Spacing that is part of a calc() with a token is fine; a bare px value is not.
      const lines = strip(css).split(/[;}]/);
      for (const declaration of lines) {
        expect(declaration, path).not.toMatch(rawSpacing);
      }
    }
  });
});

describe('contrast (WCAG AA, 4.5:1 for text)', () => {
  function atLeast(label: string, foreground: Rgb, background: Rgb, minimum = 4.5) {
    expect(contrast(foreground, background), label).toBeGreaterThanOrEqual(minimum);
  }

  for (const theme of THEMES) {
    describe(theme, () => {
      const c = (name: string) => color(theme, name);
      const surfaces = ['--bg', '--surface', '--surface-2', '--surface-3'];

      it('main and supporting text on every surface', () => {
        for (const surface of surfaces) {
          atLeast(`text on ${surface}`, c('--text'), c(surface));
          atLeast(`text-muted on ${surface}`, c('--text-muted'), c(surface));
        }
      });

      it('the hatch of the areas not received is visible on their fill, and the fill apart from the viewer background (3:1 for graphics)', () => {
        atLeast('missing-line on missing-fill', c('--missing-line'), c('--missing-fill'), 3);
        // The fill is told apart from the stage it lies on by the hatch, and by the text of the legend.
        atLeast('missing-line on the stage', c('--missing-line'), c('--surface-3'), 3);
        atLeast('text on the legend surface', c('--text'), c('--surface-2'));
      });

      it('subtle text on the surfaces it is used on', () => {
        for (const surface of ['--bg', '--surface', '--surface-2']) {
          atLeast(`text-faint on ${surface}`, c('--text-faint'), c(surface));
        }
      });

      it('accent text (-fg) on surfaces and on tinted backgrounds', () => {
        for (const role of ACCENTS) {
          const fg = c(`--acc-${role}-fg`);
          for (const surface of ['--bg', '--surface', '--surface-2']) {
            atLeast(`${role}-fg on ${surface}`, fg, c(surface));
          }
          atLeast(`${role}-fg on alert tint`, fg, mix(c(`--acc-${role}`), 10, c('--surface')));
          atLeast(`${role}-fg on chip tint`, fg, mix(c(`--acc-${role}`), 14, c('--surface')));
          atLeast(`text on alert tint ${role}`, c('--text'), mix(c(`--acc-${role}`), 10, c('--surface')));
        }
      });

      it('text on solid accents', () => {
        for (const solid of ['--acc-info-solid', '--acc-success-solid', '--acc-attention-solid', '--acc-error']) {
          atLeast(`on-accent on ${solid}`, c('--on-accent'), c(solid));
        }
      });

      it('non-text indicators reach 3:1 against the surface', () => {
        for (const role of ACCENTS) {
          atLeast(`${role} accent`, c(`--acc-${role}`), c('--surface'), 3);
        }
        atLeast('border of a field', c('--text-faint'), c('--surface-2'), 3);
      });
    });
  }
});
