// SPDX-License-Identifier: GPL-3.0-or-later

import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import type { CatalogField, CatalogSource } from './textSearchApi';

/** The name of a field of the catalogue in the language of the interface; a field with no text is shown by its key. */
export function useFieldLabel(): (field: CatalogField) => string {
  const { t, has } = useI18n();
  return (field) => (has(field.labelKey) ? t(field.labelKey as TranslationKey) : field.key);
}

/** The name of a source in the language of the interface. */
export function useSourceLabel(): (source: CatalogSource) => string {
  const { t, has } = useI18n();
  return (source) => (has(source.titleKey) ? t(source.titleKey as TranslationKey) : source.title);
}
