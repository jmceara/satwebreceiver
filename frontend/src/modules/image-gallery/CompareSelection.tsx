// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';
import { Link, type To } from 'react-router';

import type { ProductItem } from '../../api/types';
import { Button } from '../../components/Button';
import { type CardSelection } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';
import { SELECTION_LIMIT } from '../image-comparison/comparison';

export interface CompareSelection {
  /** Selection mode: the cards carry a box. */
  readonly active: boolean;
  /** The marked images, in the order they were marked (the first is A). They stay while the person pages. */
  readonly items: readonly ProductItem[];
  readonly setActive: (active: boolean) => void;
  readonly toggle: (product: ProductItem) => void;
  readonly clear: () => void;
  readonly cardOf: (product: ProductItem) => CardSelection;
}

/**
 * The selection of the gallery for the comparison (task 172). Two images can be marked; a third is
 * refused (its box is disabled and the bar says why) until one is unmarked, so a mark is never
 * replaced silently. The marks survive paging, filtering and grouping, and are cleared only by the
 * person (the Clear button) or by leaving selection mode.
 */
export function useCompareSelection(): CompareSelection {
  const [active, setActiveState] = useState(false);
  const [items, setItems] = useState<readonly ProductItem[]>([]);
  const setActive = useCallback((next: boolean) => {
    setActiveState(next);
    if (!next) setItems([]);
  }, []);
  const toggle = useCallback((product: ProductItem) => {
    setItems((current) => {
      if (current.some((item) => item.id === product.id)) return current.filter((item) => item.id !== product.id);
      return current.length >= SELECTION_LIMIT ? current : [...current, product];
    });
  }, []);
  const clear = useCallback(() => {
    setItems([]);
  }, []);
  const cardOf = (product: ProductItem): CardSelection => ({
    selected: items.some((item) => item.id === product.id),
    disabled: items.length >= SELECTION_LIMIT,
    onToggle: () => {
      toggle(product);
    },
  });
  return { active, items, setActive, toggle, clear, cardOf };
}

/** The bar of the selection mode: what is marked (A and B), why no more can be, and the Compare and Clear actions. */
export function CompareBar({ selection, compareTo }: { readonly selection: CompareSelection; readonly compareTo: (a: string, b: string) => To }) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const [first, second] = selection.items;
  const full = selection.items.length >= SELECTION_LIMIT;
  const name = (product: ProductItem) =>
    [product.satellite ?? t('gallery.unknown'), product.channel === null ? t('gallery.unknown') : t('gallery.channel', { channel: product.channel }), formatDateTime(new Date(product.time), 'utc')].join(', ');
  return (
    <div className="gallery-selection" role="region" aria-label={t('comparison.selection.title')}>
      <span className="gallery-selection-text" role="status">
        {t('comparison.selection.count', { count: formatNumber(selection.items.length), max: formatNumber(SELECTION_LIMIT) })}
      </span>
      <ul className="gallery-selection-items" aria-label={t('comparison.selection.items')}>
        {selection.items.map((product, index) => (
          <li key={product.id} className="gallery-selection-text">
            <strong>{index === 0 ? 'A' : 'B'}</strong> {name(product)}
          </li>
        ))}
      </ul>
      {full ? (
        <span className="gallery-selection-text">{t('comparison.selection.full')}</span>
      ) : (
        <span className="gallery-selection-text">{t('comparison.selection.hint')}</span>
      )}
      {first !== undefined && second !== undefined ? (
        <Link className="button button-primary" to={compareTo(first.id, second.id)}>
          {t('comparison.selection.compare')}
        </Link>
      ) : (
        <Button variant="primary" disabled>
          {t('comparison.selection.compare')}
        </Button>
      )}
      <Button variant="secondary" disabled={selection.items.length === 0} onClick={selection.clear}>
        {t('comparison.selection.clear')}
      </Button>
    </div>
  );
}
