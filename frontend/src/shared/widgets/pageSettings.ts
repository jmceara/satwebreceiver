// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { PageRange, PageSettings } from './types';

const NONE: PageSettings = {};

/** The range a page starts from until the person picks one. */
export const DEFAULT_PAGE_RANGE: PageRange = '6h';

/** The settings of the page being drawn (range, compare, synchronised zoom): what a widget starts from. */
export const PageSettingsContext = createContext<PageSettings>(NONE);

export function usePageSettings(): PageSettings {
  return useContext(PageSettingsContext);
}
