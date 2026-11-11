// SPDX-License-Identifier: GPL-3.0-or-later

import { useContext } from 'react';

import { I18nContext, type I18n } from './context';

/** Translation function, current language, language change and formatting helpers. */
export function useI18n(): I18n {
  const value = useContext(I18nContext);
  if (value === null) {
    throw new Error('useI18n must be used inside an I18nProvider');
  }
  return value;
}
