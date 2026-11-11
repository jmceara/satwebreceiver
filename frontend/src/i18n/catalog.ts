// SPDX-License-Identifier: GPL-3.0-or-later

import en from './locales/en.json';
import ptBR from './locales/pt-BR.json';
import type { Language } from './language';

/** Catalog as written: nested objects whose leaves are texts. */
export type Catalog = typeof en;

type LeafPaths<T> = {
  [K in keyof T & string]: T[K] extends string ? K : `${K}.${LeafPaths<T[K]>}`;
}[keyof T & string];

/** Plural forms are written as `key_one`, `key_other`, and so on; the key to use is `key`. */
type PluralSuffix = 'zero' | 'one' | 'two' | 'few' | 'many' | 'other';
type WithoutPluralSuffix<K extends string> = K extends `${infer Base}_${PluralSuffix}` ? Base : K;

/** Every valid key, derived from the English catalog: an unknown key fails the type check. */
export type TranslationKey = WithoutPluralSuffix<LeafPaths<Catalog>>;

/** Dot-separated key to text. */
export type FlatCatalog = ReadonlyMap<string, string>;

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null;
}

export function flatten(catalog: Record<string, unknown>, prefix = ''): Map<string, string> {
  const flat = new Map<string, string>();
  for (const [name, value] of Object.entries(catalog)) {
    const key = prefix === '' ? name : `${prefix}.${name}`;
    if (typeof value === 'string') flat.set(key, value);
    else if (isRecord(value)) {
      for (const [innerKey, text] of flatten(value, key)) flat.set(innerKey, text);
    }
  }
  return flat;
}

/** Both catalogs are bundled with the application; nothing is fetched. */
export const CATALOGS: Readonly<Record<Language, FlatCatalog>> = {
  en: flatten(en),
  'pt-BR': flatten(ptBR),
};
