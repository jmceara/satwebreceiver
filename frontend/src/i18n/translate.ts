// SPDX-License-Identifier: GPL-3.0-or-later

import { CATALOGS, type FlatCatalog, type TranslationKey } from './catalog';
import { formatNumber } from './format';
import { DEFAULT_LANGUAGE, type Language } from './language';

/** Named values for `{name}` placeholders. A number named `count` also selects the plural form. */
export type TranslationValues = Readonly<Record<string, string | number>>;

export interface Translator {
  /** Text of a key in the selected language, with the values interpolated. */
  readonly t: (key: TranslationKey, values?: TranslationValues) => string;
  /** Whether the selected language has a text for the key (no fallback is applied). */
  readonly has: (key: string) => boolean;
  /** Text for an error code of the API (`errors.<code>`), or the generic message for an unknown code. */
  readonly translateError: (code: string) => string;
}

interface TranslatorOptions {
  readonly language: Language;
  /** Catalogs to use; the bundled ones by default. Tests pass controlled catalogs. */
  readonly catalogs?: Readonly<Record<Language, FlatCatalog>>;
  /** Development shows the key of a missing text; production shows the English text. */
  readonly development?: boolean;
  /** Called once per missing key. */
  readonly onMissing?: (key: string, language: Language) => void;
}

const reported = new Set<string>();

function reportOnce(key: string, language: Language): void {
  const id = `${language}:${key}`;
  if (reported.has(id)) return;
  reported.add(id);
  console.warn(`Missing translation: ${key} (${language})`);
}

function interpolate(template: string, values: TranslationValues | undefined, language: Language): string {
  if (values === undefined) return template;
  return template.replace(/\{(\w+)\}/g, (placeholder, name: string) => {
    const value = values[name];
    if (value === undefined) return placeholder;
    return typeof value === 'number' ? formatNumber(language, value) : value;
  });
}

export function createTranslator({
  language,
  catalogs = CATALOGS,
  development = import.meta.env.DEV,
  onMissing = reportOnce,
}: TranslatorOptions): Translator {
  const own = catalogs[language];
  const fallback = catalogs[DEFAULT_LANGUAGE];
  const rules = new Intl.PluralRules(language);
  const reportedHere = new Set<string>();

  function lookup(catalog: FlatCatalog, key: string, values?: TranslationValues): string | undefined {
    const count = values?.['count'];
    if (typeof count === 'number') {
      const form = catalog.get(`${key}_${rules.select(count)}`) ?? catalog.get(`${key}_other`);
      if (form !== undefined) return form;
    }
    return catalog.get(key);
  }

  function t(key: TranslationKey, values?: TranslationValues): string {
    const found = lookup(own, key, values);
    if (found !== undefined) return interpolate(found, values, language);
    if (!reportedHere.has(key)) {
      reportedHere.add(key);
      onMissing(key, language);
    }
    if (development) return key;
    const english = lookup(fallback, key, values);
    return english === undefined ? key : interpolate(english, values, DEFAULT_LANGUAGE);
  }

  function translateError(code: string): string {
    const key = `errors.${code}`;
    return own.has(key) ? t(key as TranslationKey) : t('errors.unknown');
  }

  return { t, has: (key) => own.has(key), translateError };
}
