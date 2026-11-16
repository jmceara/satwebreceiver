// SPDX-License-Identifier: GPL-3.0-or-later

import { useMatches } from 'react-router';

import type { TranslationKey } from '../i18n/catalog';

/** One step of the breadcrumb. The last step is the current page and has no link. */
export interface Crumb {
  readonly labelKey: TranslationKey;
  readonly to?: string | undefined;
  /** Names of the parameters of the current address that the link keeps (the page of the list it came from). */
  readonly carry?: readonly string[] | undefined;
}

/** What a page tells the layout: its title and its breadcrumb trail, both as catalog keys. */
export interface PageMeta {
  readonly titleKey: TranslationKey;
  readonly crumbs: readonly Crumb[];
}

/** Shape of the `handle` of a route that is a page. */
export interface RouteHandle {
  readonly page: PageMeta;
}

function isRouteHandle(value: unknown): value is RouteHandle {
  return typeof value === 'object' && value !== null && 'page' in value;
}

/** Metadata of the deepest matched route that provides it, or `undefined` when none does. */
export function usePageMeta(): PageMeta | undefined {
  const matches = useMatches();
  for (const match of [...matches].reverse()) {
    if (isRouteHandle(match.handle)) return match.handle.page;
  }
  return undefined;
}
