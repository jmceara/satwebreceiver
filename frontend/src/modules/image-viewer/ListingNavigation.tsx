// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight } from 'lucide-react';
import { useEffect, useRef } from 'react';

import type { ProductNeighbors } from '../../api/types';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { useI18n } from '../../i18n/useI18n';

/** The neighbors of the product in its listing, as far as they are known. */
export type NeighborsState =
  | { readonly status: 'loading' }
  /** The product is not part of the listing (or the listing is not known). */
  | { readonly status: 'none' }
  | { readonly status: 'error' }
  | { readonly status: 'ready'; readonly neighbors: ProductNeighbors };

/** Which of the two buttons had the focus when the person moved: the new viewer gives it back. */
export type NavigationFocus = 'previous' | 'next' | null;

interface ListingNavigationProps {
  readonly state: NeighborsState;
  readonly onPrevious: () => void;
  readonly onNext: () => void;
  /** The button to give the focus to once the neighbors are known (set by the move, cleared by `onFocused`). */
  readonly focus: NavigationFocus;
  readonly onFocused: () => void;
}

/**
 * Previous and next image of the listing and the place in it. The first and the last image have the
 * matching button disabled; while the neighbors are not known, or the image is not part of the
 * listing, both are. After a move the focus goes back to the button that was used (or to the other,
 * at the end of the listing), so the keyboard keeps its place.
 */
export function ListingNavigation({ state, onPrevious, onNext, focus, onFocused }: ListingNavigationProps) {
  const { t, formatNumber } = useI18n();
  const previous = useRef<HTMLButtonElement | null>(null);
  const next = useRef<HTMLButtonElement | null>(null);
  const neighbors = state.status === 'ready' ? state.neighbors : null;

  useEffect(() => {
    if (focus === null || neighbors === null) return;
    const [first, second] = focus === 'next' ? [next, previous] : [previous, next];
    const target = first.current?.disabled === false ? first.current : second.current?.disabled === false ? second.current : null;
    target?.focus();
    onFocused();
  }, [neighbors, focus, onFocused]);

  return (
    <div className="viewer-nav" role="group" aria-label={t('viewer.nav.group')}>
      <IconButton
        ref={previous}
        label={t('viewer.nav.previous')}
        aria-keyshortcuts="P"
        disabled={neighbors?.previous == null}
        onClick={onPrevious}
      >
        <Icon icon={ChevronLeft} />
      </IconButton>
      {state.status === 'none' && <span className="viewer-nav-note">{t('viewer.nav.notInListing')}</span>}
      {neighbors !== null && (
        <span className="viewer-nav-position" aria-live="polite">
          {t('viewer.nav.position', { position: formatNumber(neighbors.position), total: formatNumber(neighbors.total) })}
        </span>
      )}
      <IconButton
        ref={next}
        label={t('viewer.nav.next')}
        aria-keyshortcuts="N"
        disabled={neighbors?.next == null}
        onClick={onNext}
      >
        <Icon icon={ChevronRight} />
      </IconButton>
    </div>
  );
}
