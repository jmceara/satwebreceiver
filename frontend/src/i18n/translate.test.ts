// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it, vi } from 'vitest';

import type { FlatCatalog } from './catalog';
import type { Language } from './language';
import { createTranslator } from './translate';

// Controlled catalogs: the keys below do not exist in the real catalog, so they are cast.
const key = (value: string) => value as never;

const CATALOGS: Record<Language, FlatCatalog> = {
  en: new Map([
    ['hello', 'Hello, {name}!'],
    ['files_one', '{count} file'],
    ['files_other', '{count} files'],
    ['onlyEnglish', 'Only in English'],
    ['errors.unknown', 'Something went wrong.'],
    ['errors.config.invalid_value', 'A setting has an invalid value.'],
  ]),
  'pt-BR': new Map([
    ['hello', 'Olá, {name}!'],
    ['files_one', '{count} arquivo'],
    ['files_other', '{count} arquivos'],
    ['errors.unknown', 'Algo deu errado.'],
    ['errors.config.invalid_value', 'Uma configuração tem valor inválido.'],
  ]),
};

function translator(language: Language, extra: { development?: boolean; onMissing?: (key: string) => void } = {}) {
  return createTranslator({ language, catalogs: CATALOGS, development: false, ...extra });
}

describe('interpolation', () => {
  it('replaces named values in both languages', () => {
    expect(translator('en').t(key('hello'), { name: 'Ana' })).toBe('Hello, Ana!');
    expect(translator('pt-BR').t(key('hello'), { name: 'Ana' })).toBe('Olá, Ana!');
  });

  it('keeps a placeholder visible when its value is missing', () => {
    expect(translator('en').t(key('hello'))).toBe('Hello, {name}!');
    expect(translator('en').t(key('hello'), {})).toBe('Hello, {name}!');
  });

  it('formats numbers by language', () => {
    expect(translator('en').t(key('files_other'), { count: 1234 })).toBe('1,234 files');
    expect(translator('pt-BR').t(key('files_other'), { count: 1234 })).toBe('1.234 arquivos');
  });
});

describe('plural forms', () => {
  it('select the form of the language', () => {
    const en = translator('en');
    expect(en.t(key('files'), { count: 1 })).toBe('1 file');
    expect(en.t(key('files'), { count: 0 })).toBe('0 files');
    expect(en.t(key('files'), { count: 2 })).toBe('2 files');
    const pt = translator('pt-BR');
    expect(pt.t(key('files'), { count: 1 })).toBe('1 arquivo');
    // In Brazilian Portuguese zero takes the singular form.
    expect(pt.t(key('files'), { count: 0 })).toBe('0 arquivo');
    expect(pt.t(key('files'), { count: 5 })).toBe('5 arquivos');
  });
});

describe('missing keys', () => {
  it('show the key itself in development and report once', () => {
    const onMissing = vi.fn();
    const { t } = translator('pt-BR', { development: true, onMissing });
    expect(t(key('onlyEnglish'))).toBe('onlyEnglish');
    expect(t(key('onlyEnglish'))).toBe('onlyEnglish');
    expect(onMissing).toHaveBeenCalledTimes(1);
    expect(onMissing).toHaveBeenCalledWith('onlyEnglish', 'pt-BR');
  });

  it('show the English text in production and report once', () => {
    const onMissing = vi.fn();
    const { t } = translator('pt-BR', { development: false, onMissing });
    expect(t(key('onlyEnglish'))).toBe('Only in English');
    expect(t(key('onlyEnglish'))).toBe('Only in English');
    expect(onMissing).toHaveBeenCalledTimes(1);
  });

  it('never show an empty string, even when the key exists nowhere', () => {
    expect(translator('en').t(key('nowhere'))).toBe('nowhere');
  });

  it('are reported to the console by default', () => {
    const warn = vi.spyOn(console, 'warn').mockImplementation(() => undefined);
    createTranslator({ language: 'en', catalogs: CATALOGS, development: true }).t(key('console.once'));
    createTranslator({ language: 'en', catalogs: CATALOGS, development: true }).t(key('console.once'));
    expect(warn).toHaveBeenCalledTimes(1);
    warn.mockRestore();
  });
});

describe('error codes of the API', () => {
  it('are translated through the errors group', () => {
    expect(translator('en').translateError('config.invalid_value')).toBe('A setting has an invalid value.');
    expect(translator('pt-BR').translateError('config.invalid_value')).toBe('Uma configuração tem valor inválido.');
  });

  it('fall back to the generic message for an unknown code', () => {
    expect(translator('en').translateError('storage.unheard_of')).toBe('Something went wrong.');
    expect(translator('pt-BR').translateError('storage.unheard_of')).toBe('Algo deu errado.');
  });
});

describe('typed keys', () => {
  it('reject a key that does not exist (checked by the type check)', () => {
    const { t } = createTranslator({ language: 'en', development: false, onMissing: () => undefined });
    // @ts-expect-error The key is not in the catalog: if this line compiled, typed keys would be broken.
    t('common.doesNotExist');
    expect(t('common.save')).toBe('Save');
  });
});

describe('bundled catalogs', () => {
  it('translate the real keys in both languages', () => {
    expect(createTranslator({ language: 'en' }).t('common.cancel')).toBe('Cancel');
    expect(createTranslator({ language: 'pt-BR' }).t('common.cancel')).toBe('Cancelar');
    expect(createTranslator({ language: 'pt-BR' }).translateError('anything.else')).toBe('Algo deu errado. Tente novamente.');
  });
});
