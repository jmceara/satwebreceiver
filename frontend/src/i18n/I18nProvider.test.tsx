// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

import { accessibilityViolations } from '../test/axe';
import { I18nProvider } from './I18nProvider';
import { LANGUAGE_NAMES, LANGUAGE_STORAGE_KEY, LANGUAGES } from './language';
import { useI18n } from './useI18n';

function Sample() {
  const { t, language, setLanguage, formatNumber, formatDateTime, translateError } = useI18n();
  return (
    <main>
      <h1>{t('modules.dashboard')}</h1>
      <p data-testid="save">{t('common.save')}</p>
      <p data-testid="state">{t('states.notImplemented')}</p>
      <p data-testid="number">{formatNumber(1234.5)}</p>
      <p data-testid="time">{formatDateTime(new Date('2026-11-11T14:05:09Z'), 'utc')}</p>
      <p data-testid="error">{translateError('storage.whatever')}</p>
      <p data-testid="language">{language}</p>
      {LANGUAGES.map((option) => (
        <button
          key={option}
          type="button"
          onClick={() => {
            setLanguage(option);
          }}
        >
          {LANGUAGE_NAMES[option]}
        </button>
      ))}
    </main>
  );
}

beforeEach(() => {
  window.localStorage.clear();
  document.documentElement.lang = '';
});

afterEach(() => {
  vi.restoreAllMocks();
});

describe('I18nProvider', () => {
  it('renders English and sets the document language by default', () => {
    render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    expect(screen.getByTestId('save')).toHaveTextContent('Save');
    expect(screen.getByTestId('number')).toHaveTextContent('1,234.5');
    expect(document.documentElement.lang).toBe('en');
  });

  it('switches to Brazilian Portuguese without reloading, and stores the choice', async () => {
    const user = userEvent.setup();
    render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    await user.click(screen.getByRole('button', { name: 'Português (Brasil)' }));
    expect(screen.getByTestId('save')).toHaveTextContent('Salvar');
    expect(screen.getByTestId('number')).toHaveTextContent('1.234,5');
    expect(screen.getByTestId('error')).toHaveTextContent('Algo deu errado. Tente novamente.');
    expect(screen.getByTestId('time')).toHaveTextContent('UTC');
    expect(document.documentElement.lang).toBe('pt-BR');
    expect(window.localStorage.getItem(LANGUAGE_STORAGE_KEY)).toBe('pt-BR');
  });

  it('keeps module names and states identical when the language changes', async () => {
    const user = userEvent.setup();
    render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    const before = [screen.getByRole('heading').textContent, screen.getByTestId('state').textContent];
    await user.click(screen.getByRole('button', { name: 'Português (Brasil)' }));
    expect([screen.getByRole('heading').textContent, screen.getByTestId('state').textContent]).toEqual(before);
  });

  it('remembers the language after a reload (a new mount reads the stored choice)', async () => {
    const user = userEvent.setup();
    const first = render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    await user.click(screen.getByRole('button', { name: 'Português (Brasil)' }));
    first.unmount();
    document.documentElement.lang = '';
    render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    expect(screen.getByTestId('language')).toHaveTextContent('pt-BR');
    expect(screen.getByTestId('save')).toHaveTextContent('Salvar');
    expect(document.documentElement.lang).toBe('pt-BR');
  });

  it('falls back to English for a corrupted stored value', () => {
    window.localStorage.setItem(LANGUAGE_STORAGE_KEY, '<<corrupted>>');
    render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    expect(screen.getByTestId('language')).toHaveTextContent('en');
    expect(document.documentElement.lang).toBe('en');
  });

  it('works for the session when storage is unavailable', async () => {
    vi.spyOn(Storage.prototype, 'getItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    vi.spyOn(Storage.prototype, 'setItem').mockImplementation(() => {
      throw new Error('blocked');
    });
    const user = userEvent.setup();
    render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    await user.click(screen.getByRole('button', { name: 'Português (Brasil)' }));
    expect(screen.getByTestId('save')).toHaveTextContent('Salvar');
  });

  it('starts from the language given by a test', () => {
    render(
      <I18nProvider initialLanguage="pt-BR">
        <Sample />
      </I18nProvider>,
    );
    expect(screen.getByTestId('save')).toHaveTextContent('Salvar');
  });

  it('keeps the document language in step with the text, with no accessibility violations', async () => {
    document.title = 'SatWebReceiver';
    const user = userEvent.setup();
    const { container } = render(
      <I18nProvider>
        <Sample />
      </I18nProvider>,
    );
    expect(await accessibilityViolations(document.documentElement)).toEqual([]);
    await user.click(screen.getByRole('button', { name: 'Português (Brasil)' }));
    expect(document.documentElement.lang).toBe('pt-BR');
    expect(await accessibilityViolations(container)).toEqual([]);
    expect(await accessibilityViolations(document.documentElement)).toEqual([]);
  });

  it('is required: the hook fails clearly outside a provider', () => {
    vi.spyOn(console, 'error').mockImplementation(() => undefined);
    expect(() => render(<Sample />)).toThrow('useI18n must be used inside an I18nProvider');
  });
});
