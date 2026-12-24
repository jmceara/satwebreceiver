// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import { currentTheme, setTheme, type Theme } from '../app/theme';
import { useI18n } from '../i18n/useI18n';
import { useOptionalPreferencesService } from '../shared/preferences';

/** The theme the page has, and the change to the other one. */
export function useThemeSwitch(): { readonly dark: boolean; readonly label: string; readonly toggle: () => void } {
  const { t } = useI18n();
  const [theme, setThemeState] = useState<Theme>(currentTheme);
  const preferences = useOptionalPreferencesService();

  // The theme can also change from the choices in Configuration, from another device after sign-in or with the
  // colour scheme of the browser: the button shows what the page has.
  useEffect(() => {
    if (preferences === null) return undefined;
    return preferences.subscribe(() => {
      setThemeState(currentTheme());
    });
  }, [preferences]);

  return {
    dark: theme === 'dark',
    label: theme === 'dark' ? t('layout.switchToLight') : t('layout.switchToDark'),
    toggle: () => {
      const next: Theme = theme === 'dark' ? 'light' : 'dark';
      // With the preference service the choice follows the person to every device; without one it stays in this browser.
      if (preferences === null) setTheme(next);
      else preferences.update({ theme: next });
      setThemeState(next);
    },
  };
}
