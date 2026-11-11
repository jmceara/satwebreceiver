// SPDX-License-Identifier: GPL-3.0-or-later

export const LANGUAGES = ['en', 'pt-BR'] as const;

export type Language = (typeof LANGUAGES)[number];

/** English is the default (ADR-001); the browser language is never used to choose. */
export const DEFAULT_LANGUAGE: Language = 'en';

/** Language names in their own language: they do not change with the selected language. */
export const LANGUAGE_NAMES: Readonly<Record<Language, string>> = {
  en: 'English',
  'pt-BR': 'Português (Brasil)',
};

/** Browser storage key of the language choice. See docs/frontend/i18n.md for the `swr.` rule. */
export const LANGUAGE_STORAGE_KEY = 'swr.language';

export function isLanguage(value: unknown): value is Language {
  return LANGUAGES.some((language) => language === value);
}

/** Any stored value that is not a supported language means English. */
export function parseLanguage(value: unknown): Language {
  return isLanguage(value) ? value : DEFAULT_LANGUAGE;
}

export function readLanguage(): Language {
  try {
    return parseLanguage(window.localStorage.getItem(LANGUAGE_STORAGE_KEY));
  } catch {
    // Storage blocked or unavailable: the default language applies.
    return DEFAULT_LANGUAGE;
  }
}

/** Keeps the choice in the browser. Without storage the choice lasts for the session only. */
export function storeLanguage(language: Language): void {
  try {
    window.localStorage.setItem(LANGUAGE_STORAGE_KEY, language);
  } catch {
    // Storage blocked: the choice applies to this page only.
  }
}

/** The `lang` attribute of the document follows the selected language. */
export function applyLanguage(language: Language): void {
  document.documentElement.lang = language;
}
