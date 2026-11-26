// SPDX-License-Identifier: GPL-3.0-or-later

import type { CollectionItem, ItemSection, ScreenDescription } from './types';

/**
 * The address of an item and section of a collection screen (`/<module>/<item>/<section>`). The base may be a
 * tab of a module (`antenna-alignment/satellite`, ADR-038 Amendment 2): each of its parts is kept as a part.
 */
export function collectionPath(module: string, item?: string, section?: string): string {
  return ['', ...module.split('/'), item, section]
    .filter((part, index) => index === 0 || (part !== undefined && part !== ''))
    .map((part, index) => (index === 0 ? part : encodeURIComponent(part ?? '')))
    .join('/');
}

/** The prefix of the element ids of a screen: its base with any `/` made a `-`, so the ids stay plain. */
export function collectionIdPrefix(module: string): string {
  return `collection-${module.replaceAll('/', '-')}`;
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
