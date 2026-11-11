// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useLayoutEffect, useMemo, useState, type ReactNode } from 'react';

import { I18nContext, type I18n } from './context';
import { formatDate, formatDateTime, formatNumber } from './format';
import { applyLanguage, readLanguage, storeLanguage, type Language } from './language';
import { createTranslator } from './translate';

interface I18nProviderProps {
  readonly children: ReactNode;
  /** Language to start with instead of the stored one (tests). */
  readonly initialLanguage?: Language | undefined;
}

export function I18nProvider({ children, initialLanguage }: I18nProviderProps) {
  const [language, setLanguageState] = useState<Language>(() => initialLanguage ?? readLanguage());

  // Before the browser paints, so the `lang` attribute never disagrees with the text.
  useLayoutEffect(() => {
    applyLanguage(language);
  }, [language]);

  const setLanguage = useCallback((next: Language) => {
    storeLanguage(next);
    setLanguageState(next);
  }, []);

  const value = useMemo<I18n>(
    () => ({
      language,
      setLanguage,
      ...createTranslator({ language }),
      formatNumber: (number, options) => formatNumber(language, number, options),
      formatDateTime: (date, reference, timeZone) => formatDateTime(language, date, reference, timeZone),
      formatDate: (date, reference, timeZone) => formatDate(language, date, reference, timeZone),
    }),
    [language, setLanguage],
  );

  return <I18nContext.Provider value={value}>{children}</I18nContext.Provider>;
}
