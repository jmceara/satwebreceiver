// SPDX-License-Identifier: GPL-3.0-or-later

import type { CatalogSatellite } from '../../api/types';
import { localized } from '../product-catalog/catalogSearch';
import { splitKind } from './series';

type Language = 'en' | 'pt-BR';
type Text = (key: 'imageAnimation.ruleKind' | 'imageAnimation.channelName', values: Record<string, string>) => string;

/** The name of a product kind (a product type, or a product type and a rule): the catalog's name when it describes it. */
export function kindNameOf(
  kind: string,
  catalog: CatalogSatellite | null,
  language: Language,
  t: Text,
): string {
  // The outputs of a rule of automatic enhanced products are a kind of their own (task 249).
  const { productType, rule } = splitKind(kind);
  if (rule !== null) return t('imageAnimation.ruleKind', { rule });
  const described = catalog?.productKinds.find((candidate) => candidate.id === productType);
  return described?.described === true ? localized(described.name, language) : productType;
}

/** The name of a channel, with the short name the catalog gives it; `none` for a product that has no channel. */
export function channelLabel(
  channel: string | null,
  catalog: CatalogSatellite | null,
  language: Language,
  none: string,
  named: (channel: string) => string,
): string {
  if (channel === null) return none;
  const described = catalog?.channels.find((c) => c.id === channel);
  return described?.described === true ? `${named(channel)} ${localized(described.shortName, language)}` : named(channel);
}
