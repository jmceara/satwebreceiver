// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';
import { Link } from 'react-router';

import type { ApiClient } from '../../api/client';
import type { ProductDetail } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { useI18n } from '../../i18n/useI18n';
import { galleryParams } from '../image-gallery/galleryView';

/** The address of the viewer of a product, keeping the gallery parameters the viewer was reached with. */
export function viewerLinkTo(context: URLSearchParams, id: string): { pathname: string; search: string } {
  const next = galleryParams(context);
  next.set('product', id);
  return { pathname: '/image-viewer', search: `?${next.toString()}` };
}

interface DerivedNoticeProps {
  readonly product: ProductDetail;
  readonly original: string;
  readonly getProduct: ApiClient['getProduct'];
  readonly context: URLSearchParams;
}

/**
 * What an enhanced version is (task 096): a stored product made from a received one by a chain of operations,
 * with a link to that original. The original's own satellite, channel and time are read from the index, not
 * guessed from this version (which carries the same values, but the notice names the received image).
 * Where the original was received incomplete this says so instead of marking areas: the version has been
 * cropped or turned, so the areas of the original do not apply to it.
 */
export function DerivedNotice({ product, original, getProduct, context }: DerivedNoticeProps) {
  const { t, formatDateTime } = useI18n();
  const load = useCallback((signal: AbortSignal) => getProduct(original, { signal }), [getProduct, original]);
  const request = useRequest(load);
  const found = request.status === 'success' && request.data.id === original ? request.data : null;
  const name =
    found === null
      ? t('viewer.derived.theOriginal')
      : [found.satellite, found.channel === null ? null : t('gallery.channel', { channel: found.channel }), formatDateTime(new Date(found.time), 'utc')]
          .filter((part): part is string => part !== null)
          .join(', ');
  return (
    <Alert tone="info" title={t('viewer.derived.title')}>
      <p>{t('viewer.derived.of', { original: name })}</p>
      <p>{t('viewer.derived.text')}</p>
      {product.status === 'incomplete' && <p>{t('viewer.derived.incomplete')}</p>}
      <Link className="button button-secondary button-small" to={viewerLinkTo(context, original)}>
        {t('viewer.derived.openOriginal')}
      </Link>
    </Alert>
  );
}
