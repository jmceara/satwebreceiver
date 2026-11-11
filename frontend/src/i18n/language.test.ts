// SPDX-License-Identifier: GPL-3.0-or-later

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import {
  applyLanguage,
  isLanguage,
  LANGUAGE_NAMES,
  LANGUAGE_STORAGE_KEY,
  parseLanguage,
  readLanguage,
  storeLanguage,
} from './language';

beforeEach(() => {
  window.localStorage.clear();
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('language', () => {
  it('is English with empty storage', () => {
    expect(readLanguage()).toBe('en');
  });

  it('is English even when the browser language is Portuguese', () => {
    vi.spyOn(window.navigator, 'language', 'get').mockReturnValue('pt-BR');
    vi.spyOn(window.navigator, 'languages', 'get').mockReturnValue(['pt-BR', 'pt']);
    expect(readLanguage()).toBe('en');
  });

  it('persists the choice per browser', () => {
    storeLanguage('pt-BR');
    expect(window.localStorage.getItem(LANGUAGE_STORAGE_KEY)).toBe('pt-BR');
    expect(readLanguage()).toBe('pt-BR');
  });

  it.each(['fr', 'pt', 'EN', '', '{"corrupted":', 'null'])('falls back to English for the stored value %j', (value) => {
    window.localStorage.setItem(LANGUAGE_STORAGE_KEY, value);
    expect(readLanguage()).toBe('en');
  });

  it('validates values of any type', () => {
    expect(isLanguage('en')).toBe(true);
    expect(isLanguage('pt-BR')).toBe(true);
    expect(isLanguage('pt-br')).toBe(false);
    expect(parseLanguage(undefined)).toBe('en');
    expect(parseLanguage(7)).toBe('en');
  });

  it('survives unavailable storage: reading gives English and writing does not fail', () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    expect(readLanguage()).toBe('en');
    expect(() => {
      storeLanguage('pt-BR');
    }).not.toThrow();
  });

  it('sets the lang attribute of the document', () => {
    applyLanguage('pt-BR');
    expect(document.documentElement.lang).toBe('pt-BR');
    applyLanguage('en');
    expect(document.documentElement.lang).toBe('en');
  });

  it('names each language in itself', () => {
    expect(LANGUAGE_NAMES).toEqual({ en: 'English', 'pt-BR': 'Português (Brasil)' });
  });
});
