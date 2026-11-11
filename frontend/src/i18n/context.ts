// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext } from 'react';

import type { TimeReference } from './format';
import type { Language } from './language';
import type { Translator } from './translate';

export interface I18n extends Translator {
  readonly language: Language;
  /** Changes the language, keeps the choice in the browser and updates the interface without reload. */
  readonly setLanguage: (language: Language) => void;
  readonly formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string;
  readonly formatDateTime: (value: Date | number, reference: TimeReference, timeZone?: string) => string;
  readonly formatDate: (value: Date | number, reference: TimeReference, timeZone?: string) => string;
}

export const I18nContext = createContext<I18n | null>(null);
