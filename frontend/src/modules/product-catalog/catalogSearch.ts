// SPDX-License-Identifier: GPL-3.0-or-later

import type { CatalogChannel, CatalogKind, CatalogSatellite, LocalizedText } from '../../api/types';
import type { Language } from '../../i18n/language';

/** A channel the plugin describes. */
export type DescribedChannel = Extract<CatalogChannel, { readonly described: true }>;
/** A product kind the plugin describes. */
export type DescribedKind = Extract<CatalogKind, { readonly described: true }>;

/** The text in the language, or in English when the catalog has none for it. */
export function localized(text: LocalizedText, language: Language): string {
  const own = text[language];
  return own.trim() === '' ? text.en : own;
}

/** Lower case without accents, for a comparison that ignores both. */
export function normalize(text: string): string {
  return text.normalize('NFD').replace(/[̀-ͯ]/g, '').toLowerCase().trim();
}

/** What a search finds: the channels and the product kinds, best match first. */
export interface SearchResult {
  readonly channels: readonly CatalogChannel[];
  readonly kinds: readonly CatalogKind[];
}

/** Ranks: an exact number or identifier, then a name, then a descriptive text. */
const EXACT = 0;
const NAME = 1;
const TEXT = 2;

function texts(text: LocalizedText, language: Language): string[] {
  return language === 'en' ? [text.en] : [text[language], text.en];
}

function contains(haystacks: readonly string[], needle: string): boolean {
  return haystacks.some((h) => normalize(h).includes(needle));
}

function channelRank(channel: CatalogChannel, needle: string, language: Language): number | null {
  if (normalize(channel.id) === needle) return EXACT;
  if (!channel.described) return normalize(channel.id).includes(needle) ? NAME : null;
  if (String(channel.number) === needle) return EXACT;
  if (contains(texts(channel.shortName, language), needle)) return NAME;
  if (contains([...texts(channel.shows, language), ...texts(channel.uses, language)], needle)) return TEXT;
  return null;
}

function kindRank(kind: CatalogKind, needle: string, language: Language): number | null {
  if (normalize(kind.id) === needle) return EXACT;
  if (!kind.described) return normalize(kind.id).includes(needle) ? NAME : null;
  if (normalize(kind.id).includes(needle) || contains(texts(kind.name, language), needle)) return NAME;
  if (contains(texts(kind.description, language), needle)) return TEXT;
  return null;
}

function ranked<T>(items: readonly T[], rank: (item: T) => number | null): T[] {
  const found: {
    readonly item: T;
    readonly rank: number;
    readonly order: number;
  }[] = [];
  items.forEach((item, order) => {
    const r = rank(item);
    if (r !== null) found.push({ item, rank: r, order });
  });
  // Stable by the order of the catalog inside a rank.
  return found.sort((a, b) => a.rank - b.rank || a.order - b.order).map((f) => f.item);
}

/**
 * Finds the channels and product kinds of a satellite that match `query`, ignoring case and accents.
 * A channel is matched by its number, identifier, short name, and the "shows" and "uses" texts of the
 * language and of English; a kind by identifier, name and description. An empty query finds nothing.
 */
export function searchCatalog(
  catalog: Pick<CatalogSatellite, 'channels' | 'productKinds'>,
  query: string,
  language: Language,
): SearchResult {
  const needle = normalize(query);
  if (needle === '') return { channels: [], kinds: [] };
  return {
    channels: ranked(catalog.channels, (c) => channelRank(c, needle, language)),
    kinds: ranked(catalog.productKinds, (k) => kindRank(k, needle, language)),
  };
}

/** The channel of a satellite as an index value names it; the satellite is matched ignoring case. */
export function findChannel(
  catalog: { readonly satellites: readonly CatalogSatellite[] } | null,
  satellite: string | null,
  channel: string | null,
): DescribedChannel | null {
  if (catalog === null || satellite === null || channel === null) return null;
  const found = catalog.satellites
    .find((s) => s.id.toLowerCase() === satellite.toLowerCase())
    ?.channels.find((c) => c.id === channel);
  return found?.described === true ? found : null;
}
