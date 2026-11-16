// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight } from 'lucide-react';

import { useI18n } from '../i18n/useI18n';
import { Button } from './Button';
import { Icon } from './Icon';

/** A step of the pager: a page number, or the gap between two numbers. */
export type PagerItem = number | 'gap';

/**
 * The numbers a pager shows for `page` of `count` (both from 1): the first and the last page, the
 * current one and its neighbors, with a gap where pages are left out. At most seven steps.
 */
export function pagerItems(page: number, count: number): readonly PagerItem[] {
  if (count <= 7) return Array.from({ length: count }, (_, index) => index + 1);
  const shown = new Set<number>([1, count, page - 1, page, page + 1]);
  if (page <= 3) for (const n of [2, 3, 4]) shown.add(n);
  if (page >= count - 2) for (const n of [count - 3, count - 2, count - 1]) shown.add(n);
  const pages = [...shown].filter((n) => n >= 1 && n <= count).sort((a, b) => a - b);
  const items: PagerItem[] = [];
  for (const n of pages) {
    const previous = items[items.length - 1];
    // A gap that would hide a single page shows that page instead.
    if (typeof previous === 'number' && n - previous === 2) items.push(previous + 1);
    else if (typeof previous === 'number' && n - previous > 2) items.push('gap');
    items.push(n);
  }
  return items;
}

interface PagerProps {
  /** Current page, from 1. */
  readonly page: number;
  /** Number of pages; nothing is shown for fewer than two. */
  readonly pageCount: number;
  /** Called with the page to show. */
  readonly onPage: (page: number) => void;
}

/**
 * Pager of a server-side listing: previous, numbered pages, next. The current page is marked with
 * `aria-current`; it is reached with the keyboard like any group of buttons.
 */
export function Pager({ page, pageCount, onPage }: PagerProps) {
  const { t, formatNumber } = useI18n();
  if (pageCount < 2) return null;
  return (
    <nav className="pager" aria-label={t('pager.label')}>
      <Button
        size="small"
        variant="ghost"
        disabled={page <= 1}
        aria-label={t('pager.previous')}
        onClick={() => {
          onPage(page - 1);
        }}
      >
        <Icon icon={ChevronLeft} />
      </Button>
      <ol className="pager-pages">
        {pagerItems(page, pageCount).map((item, index) =>
          item === 'gap' ? (
            // The position is the identity of a gap: two never sit side by side.
            <li key={`gap-${String(index)}`} className="pager-gap" aria-hidden="true">
              …
            </li>
          ) : (
            <li key={item}>
              <Button
                size="small"
                variant={item === page ? 'primary' : 'ghost'}
                aria-current={item === page ? 'page' : undefined}
                aria-label={t('pager.page', { page: formatNumber(item) })}
                onClick={() => {
                  onPage(item);
                }}
              >
                {formatNumber(item)}
              </Button>
            </li>
          ),
        )}
      </ol>
      <Button
        size="small"
        variant="ghost"
        disabled={page >= pageCount}
        aria-label={t('pager.next')}
        onClick={() => {
          onPage(page + 1);
        }}
      >
        <Icon icon={ChevronRight} />
      </Button>
    </nav>
  );
}
