// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../i18n/useI18n';

/** The product type of an enhanced version (task 096): a version made by Image Enhancement, not a received product. */
export const ENHANCED_TYPE = 'enhanced';

/**
 * How a product type is named to the person: the types the application itself makes have a text in the catalog;
 * every other type is shown as the index delivers it (the plugins name what they receive).
 */
export function useProductTypeLabel(): (type: string) => string {
  const { t } = useI18n();
  return (type) => (type === ENHANCED_TYPE ? t('gallery.productTypes.enhanced') : type);
}

/**
 * What a product is called when it has neither a rule nor a channel (task 270): the title the index derived for it, else
 * the label of its product type. Never "unknown": the product type is always known.
 */
export function useUntitledName(): (product: { readonly title?: string | undefined; readonly productType: string }) => string {
  const typeLabel = useProductTypeLabel();
  return (product) => product.title ?? typeLabel(product.productType);
}
