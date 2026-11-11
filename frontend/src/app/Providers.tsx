// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { I18nProvider } from '../i18n/I18nProvider';

/** Providers of the application, outermost first. Later tasks add theirs here. */
export function Providers({ children }: { readonly children: ReactNode }) {
  return <I18nProvider>{children}</I18nProvider>;
}
