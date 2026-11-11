// SPDX-License-Identifier: GPL-3.0-or-later

import tokensCss from '../styles/tokens.css?raw';

export type Rgb = readonly [number, number, number];

/** Declarations of one rule of tokens.css, with `var(--x)` references to the same rule resolved. */
function declarations(selector: RegExp): Map<string, string> {
  const block = selector.exec(tokensCss)?.[1] ?? '';
  const map = new Map<string, string>();
  for (const match of block.matchAll(/(--[a-z0-9-]+)\s*:\s*([^;]+);/g)) {
    const name = match[1];
    const value = match[2];
    if (name !== undefined && value !== undefined) map.set(name, value.trim());
  }
  return map;
}

const LIGHT = declarations(/:root\s*\{([^}]*)\}/);
const DARK = declarations(/:root\[data-theme="dark"\]\s*\{([^}]*)\}/);

export type ThemeName = 'light' | 'dark';

/** Tokens declared by the rule of a theme only (the dark rule does not repeat unchanged tokens). */
export function declaredTokens(theme: ThemeName): ReadonlyMap<string, string> {
  return theme === 'light' ? LIGHT : DARK;
}

/** Effective value of a token in a theme: the dark rule overrides the light one. */
export function tokenValue(theme: ThemeName, name: string): string {
  const own = theme === 'dark' ? DARK.get(name) : undefined;
  const raw = own ?? LIGHT.get(name);
  if (raw === undefined) throw new Error(`Token ${name} is not defined`);
  const reference = /^var\((--[a-z0-9-]+)\)$/.exec(raw);
  return reference?.[1] !== undefined ? tokenValue(theme, reference[1]) : raw;
}

export function parseHex(hex: string): Rgb {
  const match = /^#([0-9a-f]{6})$/i.exec(hex);
  if (match?.[1] === undefined) throw new Error(`Not a #RRGGBB color: ${hex}`);
  const value = parseInt(match[1], 16);
  return [(value >> 16) & 255, (value >> 8) & 255, value & 255];
}

function channel(value: number): number {
  const s = value / 255;
  return s <= 0.03928 ? s / 12.92 : ((s + 0.055) / 1.055) ** 2.4;
}

export function luminance([r, g, b]: Rgb): number {
  return 0.2126 * channel(r) + 0.7152 * channel(g) + 0.0722 * channel(b);
}

/** WCAG contrast ratio between two opaque colors. */
export function contrast(a: Rgb, b: Rgb): number {
  const [light, dark] = [luminance(a), luminance(b)].sort((x, y) => y - x);
  return ((light ?? 0) + 0.05) / ((dark ?? 0) + 0.05);
}

/** `color-mix(in srgb, accent percent, base)`: the accent over the base color. */
export function mix(accent: Rgb, percent: number, base: Rgb): Rgb {
  const weight = percent / 100;
  return [0, 1, 2].map((i) => Math.round((accent[i] ?? 0) * weight + (base[i] ?? 0) * (1 - weight))) as unknown as Rgb;
}

/** Opaque color of a token in a theme. */
export function color(theme: ThemeName, name: string): Rgb {
  return parseHex(tokenValue(theme, name));
}
