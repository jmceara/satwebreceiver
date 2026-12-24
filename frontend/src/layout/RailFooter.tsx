// SPDX-License-Identifier: GPL-3.0-or-later

import { Languages, Moon, Sun } from 'lucide-react';
import { useEffect, useId, useState, type ChangeEvent } from 'react';

import { api } from '../api';
import { currentTheme, setTheme, type Theme } from '../app/theme';
import { Icon } from '../components/Icon';
import { isLanguage, LANGUAGE_NAMES, LANGUAGES } from '../i18n/language';
import { useI18n } from '../i18n/useI18n';
import { useOptionalPreferencesService } from '../shared/preferences';
import { AccountItem } from './AccountItem';

/** Application version, injected at build time from the version of the repository (`package.json`). */
const VERSION = __APP_VERSION__;

/** Footer of the menu: account and sign out (while signed in), language selector, light/dark toggle and version. */
export function RailFooter({ collapsed }: { readonly collapsed: boolean }) {
  const { t, language, setLanguage } = useI18n();
  const selectId = useId();
  const [theme, setThemeState] = useState<Theme>(currentTheme);
  const preferences = useOptionalPreferencesService();
  // The build number comes from the running backend; until it answers (or when it cannot) only MAJOR.MINOR.PATCH shows.
  const [build, setBuild] = useState<number | null>(null);

  useEffect(() => {
    const controller = new AbortController();
    api
      .getSystemInfo({ signal: controller.signal })
      .then((info) => {
        setBuild(info.build.number);
      })
      .catch(() => undefined);
    return () => {
      controller.abort();
    };
  }, []);

  // The theme can also change from the choices in Configuration, from another device after sign-in or with the
  // colour scheme of the browser: the toggle shows what the page has.
  useEffect(() => {
    if (preferences === null) return undefined;
    return preferences.subscribe(() => {
      setThemeState(currentTheme());
    });
  }, [preferences]);

  function onLanguage(event: ChangeEvent<HTMLSelectElement>) {
    if (isLanguage(event.target.value)) setLanguage(event.target.value);
  }

  function toggleTheme() {
    const next: Theme = theme === 'dark' ? 'light' : 'dark';
    // With the preference service the choice follows the person to every device; without one it stays in this browser.
    if (preferences === null) setTheme(next);
    else preferences.update({ theme: next });
    setThemeState(next);
  }

  const toggleAction = theme === 'dark' ? t('layout.switchToLight') : t('layout.switchToDark');
  const themeName = theme === 'dark' ? t('layout.themeDark') : t('layout.themeLight');
  // The accessible name starts with the visible text (WCAG 2.5.3, Label in Name) and then says the action.
  const toggleLabel = `${themeName}. ${toggleAction}`;
  return (
    <div className="rail-foot">
      <AccountItem collapsed={collapsed} />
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
        <span className="theme-toggle-text">{themeName}</span>
        <span className="knob">
          <Icon icon={theme === 'dark' ? Moon : Sun} />
        </span>
      </button>
      <div className="version-chip">{t('layout.version', { version: build === null ? VERSION : `${VERSION}.${String(build)}` })}</div>
    </div>
  );
}
