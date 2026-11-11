// SPDX-License-Identifier: GPL-3.0-or-later

import { Languages, Moon, Sun } from 'lucide-react';
import { useId, useState, type ChangeEvent } from 'react';

import { currentTheme, setTheme, type Theme } from '../app/theme';
import { Icon } from '../components/Icon';
import { isLanguage, LANGUAGE_NAMES, LANGUAGES } from '../i18n/language';
import { useI18n } from '../i18n/useI18n';

/** Application version, injected at build time from the version of the repository (`package.json`). */
const VERSION = __APP_VERSION__;

/** Footer of the menu: language selector, light/dark toggle and version. No account until authentication exists. */
export function RailFooter({ collapsed }: { readonly collapsed: boolean }) {
  const { t, language, setLanguage } = useI18n();
  const selectId = useId();
  const [theme, setThemeState] = useState<Theme>(currentTheme);

  function onLanguage(event: ChangeEvent<HTMLSelectElement>) {
    if (isLanguage(event.target.value)) setLanguage(event.target.value);
  }

  function toggleTheme() {
    const next: Theme = theme === 'dark' ? 'light' : 'dark';
    setTheme(next);
    setThemeState(next);
  }

  const toggleLabel = theme === 'dark' ? t('layout.switchToLight') : t('layout.switchToDark');
  return (
    <div className="rail-foot">
      <div className="lang-row" title={collapsed ? t('layout.language') : undefined}>
        <span className="nav-icon accent-info">
          <Icon icon={Languages} />
        </span>
        <label className="visually-hidden" htmlFor={selectId}>
          {t('layout.language')}
        </label>
        <select id={selectId} value={language} onChange={onLanguage}>
          {LANGUAGES.map((option) => (
            <option key={option} value={option} lang={option}>
              {LANGUAGE_NAMES[option]}
            </option>
          ))}
        </select>
      </div>
      <button type="button" className="theme-toggle" onClick={toggleTheme} aria-label={toggleLabel} title={toggleLabel}>
        <span className="theme-toggle-text">{theme === 'dark' ? t('layout.themeDark') : t('layout.themeLight')}</span>
        <span className="knob">
          <Icon icon={theme === 'dark' ? Moon : Sun} />
        </span>
      </button>
      <div className="version-chip">{t('layout.version', { version: VERSION })}</div>
    </div>
  );
}
