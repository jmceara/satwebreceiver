// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowLeft, ImageOff } from 'lucide-react';
import { useCallback, useState } from 'react';
import { Link, useSearchParams } from 'react-router';

import { api } from '../../api';
import { imageUrl } from '../../api/products';
import { isApiClientError } from '../../api/errors';
import type { ApiClient } from '../../api/client';
import type { ProductDetail } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { ImageViewer, type LoadedImage } from '../../components/ImageViewer';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { ProductInfoPanel } from './ProductInfoPanel';

/** Where the gallery is. */
export const GALLERY_PATH = '/image-gallery';

/** What the viewer needs from the application. */
export interface ViewerServices {
  readonly api: Pick<ApiClient, 'getProduct'>;
  /** Replaces `fetch` for the image (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again (tests). */
  readonly retryDelayMs?: number | undefined;
}

const APPLICATION_SERVICES: ViewerServices = { api };
const IDENTIFIER = /^[0-9a-f]{32}$/;

/** A positive whole number from the address, or `null`. */
function numberParam(value: string | null): number | null {
  if (value === null || !/^\d{1,7}$/.test(value)) return null;
  const n = Number(value);
  return n >= 1 ? n : null;
}

/** The gallery address that keeps the page and the page size the viewer was reached from. */
export function galleryLink(params: URLSearchParams): string {
  const page = numberParam(params.get('page'));
  const size = numberParam(params.get('size'));
  const kept = new URLSearchParams();
  if (page !== null) kept.set('page', String(page));
  if (size !== null) kept.set('size', String(size));
  const search = kept.toString();
  return search === '' ? GALLERY_PATH : `${GALLERY_PATH}?${search}`;
}

function NotFound({ back }: { readonly back: string }) {
  const { t } = useI18n();
  return (
    <Card>
      <CardBody>
        <EmptyState
          icon={ImageOff}
          title={t('viewer.notFoundTitle')}
          action={
            <Link className="button button-secondary" to={back}>
              {t('viewer.notFoundAction')}
            </Link>
          }
        >
          {t('viewer.notFoundText')}
        </EmptyState>
      </CardBody>
    </Card>
  );
}

/** The text alternative of the image: what the product is, from the product information only. */
function describe(product: ProductDetail, t: ReturnType<typeof useI18n>['t'], when: string): string {
  const parts = [
    product.satellite,
    product.channel === null ? null : t('gallery.channel', { channel: product.channel }),
    product.region,
    when,
    t(`gallery.status.${product.status}`),
  ].filter((part): part is string => part !== null);
  return parts.join(', ');
}

function Product({ id, back, services }: { readonly id: string; readonly back: string; readonly services: ViewerServices }) {
  const { t, formatDateTime } = useI18n();
  const load = useCallback((signal: AbortSignal) => services.api.getProduct(id, { signal }), [services.api, id]);
  const request = useRequest(load);
  const [shown, setShown] = useState<{ readonly id: string; readonly image: LoadedImage } | null>(null);

  if (request.data === null) {
    if (request.status === 'error') {
      const missing =
        isApiClientError(request.error) &&
        (request.error.status === 404 || request.error.code === 'image.invalid_identifier');
      return missing ? <NotFound back={back} /> : <ErrorBlock error={request.error} onRetry={request.reload} />;
    }
    return <LoadingIndicator />;
  }
  const product = request.data;
  const when = formatDateTime(new Date(product.time), 'utc');
  const loaded = shown !== null && shown.id === product.id ? shown.image : null;
  return (
    <div className="viewer-layout">
      <div className="viewer-main">
        <Card>
          <CardBody>
            {product.media === 'image' ? (
              <ImageViewer
                src={imageUrl(product.id)}
                alt={describe(product, t, when)}
                fetcher={services.fetcher}
                retryDelayMs={services.retryDelayMs}
                onLoaded={(image) => {
                  setShown({ id: product.id, image });
                }}
              />
            ) : (
              <EmptyState icon={ImageOff} title={t('viewer.notAnImageTitle')}>
                {t('viewer.notAnImageText')}
              </EmptyState>
            )}
          </CardBody>
        </Card>
        {product.status === 'incomplete' && (
          <Alert tone="attention" title={t('viewer.incompleteTitle')}>
            {t('viewer.incompleteText')}
          </Alert>
        )}
        {product.status === 'in_progress' && (
          <Alert tone="info" title={t('viewer.inProgressTitle')}>
            {t('viewer.inProgressText')}
          </Alert>
        )}
      </div>
      <aside className="viewer-side" aria-label={t('viewer.info.title')}>
        <ProductInfoPanel product={product} shown={loaded} />
      </aside>
    </div>
  );
}

/**
 * The Image Viewer: one stored image, fitted to the window or in full screen, with its product
 * information. It is reached from the gallery (`/image-viewer?product=<id>&page=<n>&size=<n>`; the
 * last two only bring the person back to the page they came from) and has no menu item. An unknown
 * or removed product says so and links to the gallery; an incomplete or in-progress one is shown with
 * its status (the marking of what is missing is a later task).
 */
export function ImageViewerPage({ services = APPLICATION_SERVICES }: { readonly services?: ViewerServices }) {
  const { t } = useI18n();
  const [params] = useSearchParams();
  const id = params.get('product');
  const back = galleryLink(params);
  const header = (
    <PageHeader
      title={t('modules.imageViewer')}
      subtitle={t('viewer.intro')}
      actions={
        <Link className="button button-secondary button-small" to={back}>
          <Icon icon={ArrowLeft} />
          {t('viewer.back')}
        </Link>
      }
    />
  );
  return (
    <>
      {header}
      {id !== null && IDENTIFIER.test(id) ? <Product key={id} id={id} back={back} services={services} /> : <NotFound back={back} />}
    </>
  );
}
