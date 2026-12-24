// SPDX-License-Identifier: GPL-3.0-or-later

import { Moon, Sun } from 'lucide-react';
import { useEffect, useState } from 'react';

import { currentTheme, setTheme, type Theme } from '../app/theme';
import { Icon } from '../components/Icon';
import { useI18n } from '../i18n/useI18n';
import { useOptionalPreferencesService } from '../shared/preferences';

/** Light or dark, in the top bar of every page. The icon and the name say what the button does. */
export function ThemeButton() {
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

  function toggle() {
    const next: Theme = theme === 'dark' ? 'light' : 'dark';
    // With the preference service the choice follows the person to every device; without one it stays in this browser.
    if (preferences === null) setTheme(next);
    else preferences.update({ theme: next });
    setThemeState(next);
  }

  const label = theme === 'dark' ? t('layout.switchToLight') : t('layout.switchToDark');
  return (
    <button type="button" className="topbar-button" onClick={toggle} aria-label={label} title={label}>
      <Icon icon={theme === 'dark' ? Sun : Moon} />
    </button>
  );
}
