// SPDX-License-Identifier: GPL-3.0-or-later

import type { CollectionItem, ItemSection, ScreenDescription } from './types';

/** The address of an item and section of a collection screen (`/<module>/<item>/<section>`). */
export function collectionPath(module: string, item?: string, section?: string): string {
  return ['', module, item, section]
    .filter((part, index) => index === 0 || (part !== undefined && part !== ''))
    .map((part, index) => (index === 0 ? part : encodeURIComponent(part ?? '')))
    .join('/');
}

/** The item and section the route names, the first ones when it names none; `null` for an unknown one. */
export function resolveRoute(
  description: ScreenDescription,
  itemId: string | undefined,
  sectionId: string | undefined,
): { readonly item: CollectionItem | null; readonly section: ItemSection | null } {
  const item = itemId === undefined ? (description.items[0] ?? null) : (description.items.find((candidate) => candidate.id === itemId) ?? null);
  if (item === null) return { item: null, section: null };
  const section =
    sectionId === undefined ? (item.sections[0] ?? null) : (item.sections.find((candidate) => candidate.id === sectionId) ?? null);
  return { item, section };
}
