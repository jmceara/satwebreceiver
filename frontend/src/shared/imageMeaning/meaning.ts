// SPDX-License-Identifier: GPL-3.0-or-later

import type { ChainStep } from '../../api/enhancement';

/**
 * What a coloured image is about (task 449). Each has its texts under `imageMeaning.<id>`: what it shows, what the
 * colours say and what it is for. The figures of the colours are the ones of the built-in tables
 * (`crates/swr-image-proc/src/catalog/tables.rs`): a table that changes takes its text with it.
 */
export const MEANINGS = [
  'infrared',
  'waterVapour',
  'shortwave',
  'visible',
  'seaTemperature',
  'landTemperature',
  'cape',
  'precipitableWater',
  'rain',
  'cloudTemperature',
  'cloudHeight',
  'falseColour',
  'falseColourNight',
  'falseColourNatural',
  'geoColor',
  'geoFusion',
  'falseColourTops',
  'dayNight',
  'splitWindow',
] as const;
export type MeaningId = (typeof MEANINGS)[number];

export type Meaning =
  | {
      readonly kind: 'known';
      readonly id: MeaningId;
      /** The colours are those of another table than the one the text describes: the legend tells them. */
      readonly otherTable?: boolean;
    }
  /** Colours of a table or steps that are not built in, over one channel: the channel says what the image is about. */
  | { readonly kind: 'channel' }
  /** Several channels put together by a recipe that is not built in. */
  | { readonly kind: 'composition' };

const known = (id: MeaningId, otherTable = false): Meaning => ({ kind: 'known', id, otherTable });

/** The gradients of the catalog. */
const GRADIENTS: Readonly<Record<string, Meaning>> = {
  'goestools-ir': known('infrared'),
  'ssec-cira-ch13': known('infrared', true),
  'satdump-ir': known('infrared', true),
  'satdump-ir-transparent': known('infrared', true),
  'goestools-wv': known('waterVapour'),
  'satdump-wv': known('waterVapour', true),
  'goestools-ch07': known('shortwave'),
  'satdump-shortwave': known('shortwave', true),
  'satdump-shortwave-transparent': known('shortwave', true),
  'l2-sst': known('seaTemperature'),
  'l2-lst': known('landTemperature'),
  'l2-dsi-cape': known('cape'),
  'l2-tpw': known('precipitableWater'),
  'l2-rrqpe': known('rain'),
  'l2-acht': known('cloudTemperature'),
  'l2-acha': known('cloudHeight'),
};

/** The colour tables of two channels. */
const TABLES: Readonly<Record<string, MeaningId>> = {
  wxstar: 'falseColour',
  'wxstar-sat20': 'falseColour',
  usradioguy: 'falseColour',
  himawari9: 'falseColour',
  'usradioguy-night': 'falseColourNight',
  'usradioguy-day-night': 'falseColourNight',
  'himawari9-night': 'falseColourNight',
  'usradioguy-natural': 'falseColourNatural',
  'split-window': 'splitWindow',
};

/** The built-in rules, for an image whose recipe is not at hand (the public gallery, an animation). */
const RULES: Readonly<Record<string, MeaningId>> = {
  'ch07-enhanced': 'shortwave',
  'ch08-enhanced': 'waterVapour',
  'ch09-enhanced': 'waterVapour',
  'ch13-enhanced': 'infrared',
  'ch14-enhanced': 'infrared',
  'ch15-enhanced': 'infrared',
  'ch02-usradioguy': 'visible',
  fc: 'falseColour',
  'fc-usradioguy': 'falseColour',
  'fc-usradioguy-night': 'falseColourNight',
  'fc-usradioguy-natural': 'falseColourNatural',
  'fc-himawari9': 'falseColour',
  'fc-himawari9-night': 'falseColourNight',
  'usrg-geocolor': 'geoColor',
  'usrg-geocolor-himawari9': 'geoColor',
  'usrg-geofusion': 'geoFusion',
  'usrg-geofusion-himawari9': 'geoFusion',
  'l2-sst': 'seaTemperature',
  'l2-lst': 'landTemperature',
  'l2-dsi': 'cape',
  'l2-tpw': 'precipitableWater',
  'l2-rrqpe': 'rain',
  'l2-acht': 'cloudTemperature',
  'l2-acha': 'cloudHeight',
};

/** The identifiers of the built-in rules that have a text. */
export const EXPLAINED_RULES: readonly string[] = Object.keys(RULES);

type Json = Readonly<Record<string, unknown>>;
const objectOf = (value: unknown): Json | null =>
  typeof value === 'object' && value !== null && !Array.isArray(value) ? (value as Json) : null;
const entryOf = <T>(map: Readonly<Record<string, T>>, key: unknown): T | undefined =>
  typeof key === 'string' && Object.hasOwn(map, key) ? map[key] : undefined;

/** What a rule makes, by its identifier; `null` for a rule of the owner. */
export function meaningOfRule(rule: string | null | undefined): Meaning | null {
  const id = entryOf(RULES, rule);
  return id === undefined ? null : known(id);
}

/** What the steps on one channel make; `null` when they colour nothing the program knows. */
export function meaningOfChain(chain: readonly ChainStep[]): Meaning | null {
  for (const step of [...chain].reverse()) {
    const preset = step.parameters['preset'];
    if (step.id === 'gradient') return entryOf(GRADIENTS, preset) ?? { kind: 'channel' };
    if (step.id === 'colormap') return { kind: 'channel' };
    if (step.id === 'lut' && preset === 'usradioguy-ch02') return known('visible');
  }
  return null;
}

/** What a recipe of several images makes: a composition (`merge`) or a composite (`base`, `top` and `mode`). */
export function meaningOfRecipe(recipe: Json): Meaning {
  const merge = objectOf(recipe['merge']);
  if (merge !== null) {
    if (merge['kind'] === 'geocolor') return known(objectOf(merge['fusion']) === null ? 'geoColor' : 'geoFusion');
    const table = merge['kind'] === 'lookup2d' ? entryOf(TABLES, merge['table']) : undefined;
    return table === undefined ? { kind: 'composition' } : known(table);
  }
  const base = objectOf(objectOf(recipe['base'])?.['composition']);
  const top = objectOf(recipe['top']);
  const steps = top === null ? null : top['chain'];
  const over = Array.isArray(steps) ? meaningOfChain(steps as readonly ChainStep[]) : null;
  if (base === null || over?.kind !== 'known' || over.id !== 'infrared') return { kind: 'composition' };
  const below = meaningOfRecipe(base);
  if (below.kind !== 'known' || below.id !== 'falseColour') return { kind: 'composition' };
  return known(objectOf(recipe['mode'])?.['type'] === 'dayNight' ? 'dayNight' : 'falseColourTops');
}

/** How an image was made, as far as it is known. */
export interface ImageMaking {
  readonly rule?: string | null | undefined;
  readonly chain?: readonly ChainStep[] | null | undefined;
  readonly recipe?: Json | null | undefined;
}

/**
 * What the image is about. The recipe it was really made with decides, because the owner can edit a built-in rule;
 * the rule answers only when the recipe is not at hand. `null` for an image with nothing to explain.
 */
export function meaningOf({ rule, chain, recipe }: ImageMaking): Meaning | null {
  if (recipe != null) return meaningOfRecipe(recipe);
  if (chain != null) return meaningOfChain(chain);
  return meaningOfRule(rule);
}
