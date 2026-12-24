// SPDX-License-Identifier: GPL-3.0-or-later

import { Images } from 'lucide-react';
import { Link } from 'react-router';

import type { ProductItem } from '../../../api/types';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { ThumbnailImage } from '../../../components/ThumbnailCard';
import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { usePageData } from '../data/PageData';
import { useImageName, useNow, useShortTime } from './imageText';
import { useNewestImages } from './newestImages';

/** Images shown in the strip. */
export const STRIP_IMAGES = 12;

/**
 * The latest images (task 409): real thumbnails of the newest indexed images. On a page with the story an image is a button that
 * shows it there (the story has the way to the viewer); on any other page it is a link to the viewer. The strip scrolls
 * sideways inside itself (the page never does); every image takes the focus, so the keyboard reaches all of them.
 */
export default function ImageStripWidget() {
  const { t, formatDateTime } = useI18n();
  const nameOf = useImageName();
  const shortTime = useShortTime();
  const now = useNow();
  const { featured, setFeatured, hasStory } = usePageData();
  const newest = useNewestImages(STRIP_IMAGES);
  if (newest.status === 'error') return <ErrorBlock error={newest.error} onRetry={newest.reload} />;
  if (newest.status === 'loading') return <LoadingIndicator />;
  const { items } = newest;
  const head = (
    <WidgetHead place="extras">
      <Link className="widget-link" to="/image-gallery">
        {t('imageStrip.all')}
      </Link>
    </WidgetHead>
  );
  if (items.length === 0) {
    return (
      <>
        {head}
        <EmptyState icon={Images} title={t('imageStrip.emptyTitle')}>
          {t('imageStrip.emptyText')}
        </EmptyState>
      </>
    );
  }
  const card = (product: ProductItem) => (
    <>
      <ThumbnailImage product={product} />
      <b>{nameOf(product)}</b>
      <time dateTime={product.time} title={formatDateTime(new Date(product.time), 'utc')}>
        {shortTime(product.time, now)}
      </time>
    </>
  );
  const chosen = featured?.id ?? items[0]?.id;
  return (
    <>
      {head}
      <ul className="image-strip" aria-label={t('imageStrip.region')}>
        {items.map((product, index) => (
          <li key={product.id}>
            {hasStory ? (
              <button
                type="button"
                className="image-strip-item"
                aria-pressed={product.id === chosen}
                onClick={() => {
                  // The newest image follows what arrives; any other stays until another is picked.
                  setFeatured(index === 0 ? null : product);
                }}
              >
                {card(product)}
              </button>
            ) : (
              <Link className="image-strip-item" to={{ pathname: '/image-viewer', search: `?product=${encodeURIComponent(product.id)}` }}>
                {card(product)}
              </Link>
            )}
          </li>
        ))}
      </ul>
    </>
  );
}
