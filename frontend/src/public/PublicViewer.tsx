// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight, Download, Info, X } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';

import {
  publicDownloadUrl,
  publicImageUrl,
  publicPreviewUrl,
  publicTileUrl,
  type PublicProduct,
} from '../api/publicGallery';
import { Icon } from '../components/Icon';
import { IconButton } from '../components/IconButton';
import { ImageViewer } from '../components/ImageViewer';
import { useViewTransform } from '../components/useViewTransform';
import { ZoomControls } from '../components/ZoomControls';
import { useI18n } from '../i18n/useI18n';
import type { PublicGalleryClient } from './PublicGalleryApp';
import { utcClock } from './naming';

interface PublicViewerProps {
  readonly api: Pick<PublicGalleryClient, 'getPublicTilesManifest'>;
  readonly fetcher?: typeof fetch | undefined;
  /** The images the viewer steps through, newest first. */
  readonly items: readonly PublicProduct[];
  readonly index: number;
  readonly name: (product: PublicProduct) => string;
  readonly onIndex: (index: number) => void;
  readonly onClose: () => void;
}

/**
 * The viewer of the public gallery: a dialog over the page with the image, zoom by wheel, pinch, keys and buttons, the
 * zoom tiles of the published image, the previous and next images, its details and its download. The image area is
 * always dark: satellite pictures read best on black.
 */
export function PublicViewer({ api, fetcher, items, index, name, onIndex, onClose }: PublicViewerProps) {
  const { t, language, formatDateTime } = useI18n();
  const titleId = useId();
  const view = useViewTransform();
  const { setImage, fit } = view;
  const [details, setDetails] = useState(false);
  const close = useRef<HTMLButtonElement | null>(null);
  const dialog = useRef<HTMLDivElement | null>(null);
  const product = items[index];

  const width = product?.widthPx ?? null;
  const height = product?.heightPx ?? null;
  const id = product?.id;
  useEffect(() => {
    fit();
    setImage(width !== null && height !== null ? { width, height } : null);
  }, [id, width, height, setImage, fit]);

  useEffect(() => {
    close.current?.focus({ preventScroll: true });
    const body = document.body.style.overflow;
    document.body.style.overflow = 'hidden';
    return () => {
      document.body.style.overflow = body;
    };
  }, []);

  const previous = index + 1 < items.length ? () => { onIndex(index + 1); } : null;
  const next = index > 0 ? () => { onIndex(index - 1); } : null;

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.key === 'Escape') {
        event.preventDefault();
        onClose();
      } else if (event.key === 'Tab' && dialog.current !== null) {
        // The focus stays in the dialog.
        const focusable = [...dialog.current.querySelectorAll<HTMLElement>('button:not([disabled]), a[href], [tabindex="0"]')];
        const first = focusable[0];
        const last = focusable[focusable.length - 1];
        if (event.shiftKey && document.activeElement === first) {
          event.preventDefault();
          last?.focus();
        } else if (!event.shiftKey && document.activeElement === last) {
          event.preventDefault();
          first?.focus();
        }
      }
    };
    document.addEventListener('keydown', onKey);
    return () => {
      document.removeEventListener('keydown', onKey);
    };
  }, [onClose]);

  if (product === undefined) return null;
  const clock = utcClock(product.time, language);
  const title = name(product);

  return (
    <div className="pg-viewer" role="dialog" aria-modal="true" aria-labelledby={titleId} ref={dialog}>
      <header className="pg-viewer-top">
        <div className="pg-viewer-title">
          <h2 id={titleId}>{title}</h2>
          <p>
            {[(product.satellite ?? '').toUpperCase(), product.region ?? '', formatDateTime(Date.parse(product.time), 'utc')]
              .filter((part) => part !== '')
              .join(' · ')}
          </p>
        </div>
        <div className="pg-viewer-actions">
          <button
            type="button"
            className="pg-viewer-button"
            aria-pressed={details}
            onClick={() => {
              setDetails((open) => !open);
            }}
          >
            <Icon icon={Info} />
            <span className="pg-label">{t('publicGallery.details')}</span>
          </button>
          <a className="pg-viewer-button" href={publicDownloadUrl(product.id)} download>
            <Icon icon={Download} />
            <span className="pg-label">{t('publicGallery.download')}</span>
          </a>
          <button
            ref={close}
            type="button"
            className="pg-viewer-button pg-icon-only"
            aria-label={t('publicGallery.close')}
            title={t('publicGallery.close')}
            onClick={onClose}
          >
            <Icon icon={X} />
          </button>
        </div>
      </header>
      <div className="pg-viewer-body">
        <div className="pg-viewer-stage">
          <ImageViewer
            key={product.id}
            src={publicPreviewUrl(product.id)}
            preview
            fallbackSrc={publicImageUrl(product.id)}
            alt={t('publicGallery.openImage', { product: title, time: clock })}
            label={t('publicGallery.viewer')}
            view={view}
            tiles={{
              id: product.id,
              api: { getTilesManifest: (tileId, options) => api.getPublicTilesManifest(tileId, options) },
              tileUrl: (z, x, y) => publicTileUrl(product.id, z, x, y),
            }}
            onLoaded={(image) => {
              if (width === null && image.variant !== 'preview') setImage({ width: image.width, height: image.height });
            }}
            navigation={{ previous, next }}
            fetcher={fetcher}
            toolbar={<ZoomControls view={view} />}
          />
          <IconButton
            className="pg-viewer-nav pg-prev"
            label={t('publicGallery.previous')}
            disabled={previous === null}
            onClick={previous ?? undefined}
          >
            <Icon icon={ChevronLeft} />
          </IconButton>
          <IconButton
            className="pg-viewer-nav pg-next"
            label={t('publicGallery.next')}
            disabled={next === null}
            onClick={next ?? undefined}
          >
            <Icon icon={ChevronRight} />
          </IconButton>
        </div>
        {details && (
          <aside className="pg-viewer-panel" aria-label={t('publicGallery.details')}>
            <dl>
              <dt>{t('publicGallery.product')}</dt>
              <dd>{title}</dd>
              <dt>{t('publicGallery.satellite')}</dt>
              <dd>{(product.satellite ?? '').toUpperCase()}</dd>
              {product.region !== null && (
                <>
                  <dt>{t('publicGallery.region')}</dt>
                  <dd>{product.region}</dd>
                </>
              )}
              <dt>{t('publicGallery.time')}</dt>
              <dd>{formatDateTime(Date.parse(product.time), 'utc')}</dd>
              <dt>{t('publicGallery.localTime')}</dt>
              <dd>{formatDateTime(Date.parse(product.time), 'local')}</dd>
              {product.widthPx !== null && product.heightPx !== null && (
                <>
                  <dt>{t('publicGallery.size')}</dt>
                  <dd>{`${String(product.widthPx)} × ${String(product.heightPx)}`}</dd>
                </>
              )}
            </dl>
            <a className="button button-primary pg-download" href={publicDownloadUrl(product.id)} download>
              <Icon icon={Download} />
              {t('publicGallery.downloadImage')}
            </a>
            <p className="pg-note">{t('publicGallery.downloadNote')}</p>
          </aside>
        )}
      </div>
    </div>
  );
}
