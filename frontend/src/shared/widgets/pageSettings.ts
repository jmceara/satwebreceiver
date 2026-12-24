// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { PageSettings } from './types';

const NONE: PageSettings = {};

/** The settings of the page being drawn (range, compare, synchronised zoom): what a widget starts from. */
export const PageSettingsContext = createContext<PageSettings>(NONE);

export function usePageSettings(): PageSettings {
  return useContext(PageSettingsContext);
}
