// SPDX-License-Identifier: GPL-3.0-or-later

import { Images } from 'lucide-react';
import { useCallback, useEffect, useRef } from 'react';
import { Link } from 'react-router';

import { isProductsChanged } from '../../../api/guards';
import { PRODUCTS_CHANNEL } from '../../../api/types';
import { useRequest } from '../../../api/useRequest';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useUntitledName } from '../../../components/productType';
import { ThumbnailImage } from '../../../components/ThumbnailCard';
import { useI18n } from '../../../i18n/useI18n';
import { useWidgetServices } from './services';

/** Images shown in the strip. */
export const STRIP_IMAGES = 12;
/** A burst of notices is read once, this long after the last one, milliseconds. */
export const STRIP_RELOAD_MS = 2_000;

/**
 * The latest images (task 409): real thumbnails of the newest indexed images, each a link to the viewer. The strip scrolls
 * sideways inside itself (the page never does) and is a focusable region, so the keyboard can reach every image.
 */
export default function ImageStripWidget() {
  const { t, formatDateTime } = useI18n();
  const untitled = useUntitledName();
  const { content } = useWidgetServices();
  const { api, socket } = content;
  const load = useCallback((signal: AbortSignal) => api.getProducts({ media: 'image', limit: STRIP_IMAGES, offset: 0 }, { signal }), [api]);
  const request = useRequest(load);
  const { reload } = request;
  const timer = useRef<number | null>(null);

  useEffect(() => {
    const unsubscribe = socket.subscribe(PRODUCTS_CHANNEL, isProductsChanged, {
      onEvent: () => {
        if (timer.current !== null) window.clearTimeout(timer.current);
        timer.current = window.setTimeout(() => {
          timer.current = null;
          reload();
        }, STRIP_RELOAD_MS);
      },
    });
    return () => {
      unsubscribe();
      if (timer.current !== null) window.clearTimeout(timer.current);
    };
  }, [socket, reload]);

  if (request.data === null) {
    return request.status === 'error' ? <ErrorBlock error={request.error} onRetry={request.reload} /> : <LoadingIndicator />;
  }
  const items = request.data.items;
  if (items.length === 0) {
    return (
      <EmptyState icon={Images} title={t('imageStrip.emptyTitle')}>
        {t('imageStrip.emptyText')}
      </EmptyState>
    );
  }
  return (
    <div className="image-strip" role="region" aria-label={t('imageStrip.region')} tabIndex={0}>
      <ul>
        {items.map((product) => {
          const name = product.channel === null ? untitled(product) : `${product.satellite ?? ''} ${t('gallery.channel', { channel: product.channel })}`.trim();
          return (
            <li key={product.id}>
              <Link className="image-strip-item" to={{ pathname: '/image-viewer', search: `?product=${encodeURIComponent(product.id)}` }}>
                <ThumbnailImage product={product} />
                <span className="image-strip-name">{name}</span>
                <span className="image-strip-time">{formatDateTime(new Date(product.time), 'utc')}</span>
              </Link>
            </li>
          );
        })}
      </ul>
    </div>
  );
}
