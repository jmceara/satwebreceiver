// SPDX-License-Identifier: GPL-3.0-or-later

import { Moon, Sun } from 'lucide-react';

import { Icon } from '../components/Icon';
import { useThemeSwitch } from './useThemeSwitch';

/** Light or dark, in the top bar of every page. The icon and the name say what the button does. */
export function ThemeButton() {
  const { dark, label, toggle } = useThemeSwitch();
  return (
    <button type="button" className="topbar-button" onClick={toggle} aria-label={label} title={label}>
      <Icon icon={dark ? Sun : Moon} />
    </button>
  );
}
