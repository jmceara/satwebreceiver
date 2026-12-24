// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight, ArrowDownToLine, Info, X } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState } from 'react';

import {
  parseSelector,
  publicDownloadUrl,
  publicImageUrl,
  publicPreviewUrl,
  publicTileUrl,
  type PublicProduct,
  type PublicValues,
} from '../api/publicGallery';
import { Icon } from '../components/Icon';
import { IconButton } from '../components/IconButton';
import { ImageViewer } from '../components/ImageViewer';
import { useViewTransform } from '../components/useViewTransform';
import { ZoomControls } from '../components/ZoomControls';
import { useI18n } from '../i18n/useI18n';
import { lookOf, regionName, utcClock } from './naming';
import { ProductRamp } from './ProductRamp';
import { ImageMeaning, meaningOfRule } from '../shared/imageMeaning';
import { useRequest } from '../api/useRequest';
import { MAP_LAYERS, type MapLayerId } from '../api/overlay';
import { MapLinesCanvas } from '../modules/image-viewer/MapLinesCanvas';
import { prepareLayers } from '../modules/image-viewer/mapDraw';
import { shownLayers, toggleLayer, NO_LAYERS, type MapSelection } from '../modules/image-viewer/mapLayers';
import { PixelReadout } from '../modules/image-viewer/PixelReadout';
import { createPointerStore } from '../modules/image-viewer/pointerStore';
import { useMapOverlay } from '../modules/image-viewer/useMapOverlay';
import type { PublicGalleryClient } from './PublicGalleryApp';

interface PublicViewerProps {
  readonly api: Pick<PublicGalleryClient, 'getPublicTilesManifest' | 'getPublicOverlay' | 'getPublicPixel' | 'getPublicValues'>;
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
  const [chosen, setChosen] = useState<{ readonly id: string | undefined; readonly selection: MapSelection }>({ id: undefined, selection: NO_LAYERS });
  const [pointer] = useState(createPointerStore);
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

  // The map layers and the readout exist only for an image with a navigation: the borders are asked of the server once per
  // image to know (the answer is kept for when the switch is turned on), and an image without one shows neither.
  // The layers chosen belong to the image they were chosen on: another image starts with none.
  const selection = chosen.id === id ? chosen.selection : NO_LAYERS;
  const { getPublicOverlay, getPublicPixel, getPublicValues } = api;
  const asked = useMemo<MapSelection>(
    () => (selection.layers.length > 0 ? selection : { layers: ['borders'], gridStep: selection.gridStep }),
    [selection],
  );
  const map = useMapOverlay(getPublicOverlay, id ?? '', asked, id !== undefined);
  const answer = map.state.status === 'ready' ? map.state.overlay : map.state.status === 'loading' ? map.state.previous : null;
  const georeferenced = answer?.georeferenced === true;
  const imageWidth = view.image?.width ?? null;
  const imageHeight = view.image?.height ?? null;
  const prepared = useMemo(
    () =>
      answer === null || !answer.georeferenced || imageWidth === null || imageHeight === null
        ? []
        : prepareLayers(answer.layers, answer, { width: imageWidth, height: imageHeight }),
    [answer, imageWidth, imageHeight],
  );
  const drawn = useMemo(() => {
    const shown = shownLayers(answer, selection).map((layer) => layer.id);
    return prepared.filter((layer) => shown.includes(layer.id));
  }, [answer, prepared, selection]);
  // The calibration of the counts, to read a physical value under the pointer; none for an image that has no values.
  const loadValues = useCallback(
    (signal: AbortSignal) => (id === undefined ? Promise.resolve<PublicValues>({}) : getPublicValues(id, { signal })),
    [id, getPublicValues],
  );
  const valuesRequest = useRequest(loadValues);
  const values = valuesRequest.status === 'success' ? valuesRequest.data : null;
  const calibration = values?.calibration ?? null;
  const inherited = values?.inherited ?? null;
  const hasValues = calibration !== null || inherited?.valuesFrom !== undefined;
  const readable = georeferenced || hasValues;
  const pixelApi = useMemo(() => ({ getProductPixel: getPublicPixel }), [getPublicPixel]);
  const toggle = (layer: MapLayerId, on: boolean) => {
    setChosen({ id, selection: toggleLayer(selection, layer, on) });
  };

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
  // An image and the animation of a rule are explained alike (task 449).
  const made = parseSelector(product.product);
  const meaning = made?.kind === 'rule' || made?.kind === 'animation' ? meaningOfRule(made.value) : null;

  return (
    <div className="pg-viewer" role="dialog" aria-modal="true" aria-labelledby={titleId} ref={dialog}>
      <header className="pg-viewer-top">
        <ProductRamp look={lookOf(product.product)} className="pg-ramp-tall" />
        <div className="pg-viewer-title">
          <h2 id={titleId}>{title}</h2>
          <p>
            {[(product.satellite ?? '').toUpperCase(), product.region === null ? '' : regionName(product.region, t), formatDateTime(Date.parse(product.time), 'utc')]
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
            <Icon icon={ArrowDownToLine} />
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
            toolbar={
              <>
                <ZoomControls view={view} />
                {georeferenced && (
                  <div className="pg-map-switches" role="group" aria-label={t('publicGallery.mapLayers')}>
                    {MAP_LAYERS.map((layer) => (
                      <button
                        key={layer}
                        type="button"
                        className="pg-viewer-button"
                        aria-pressed={selection.layers.includes(layer)}
                        title={t(`viewer.map.layer.${layer}`)}
                        onClick={() => {
                          toggle(layer, !selection.layers.includes(layer));
                        }}
                      >
                        {t(`publicGallery.layer.${layer}`)}
                      </button>
                    ))}
                  </div>
                )}
              </>
            }
            stageOverlay={
              drawn.length > 0 && view.image !== null ? (
                <MapLinesCanvas layers={drawn} view={view.view} area={view.area} image={view.image} />
              ) : undefined
            }
            onPointer={readable ? pointer.set : undefined}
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
        {readable && (
          <aside className="pg-viewer-readout" aria-label={t('viewer.pixel.title')}>
            <PixelReadout id={product.id} api={pixelApi} calibration={calibration} colour={false} inherited={inherited} pointer={pointer} />
          </aside>
        )}
        {details && (
          <aside className="pg-viewer-panel" aria-label={t('publicGallery.details')}>
            <h3>{t('publicGallery.details')}</h3>
            <dl>
              <dt>{t('publicGallery.product')}</dt>
              <dd>{title}</dd>
              <dt>{t('publicGallery.satellite')}</dt>
              <dd>{(product.satellite ?? '').toUpperCase()}</dd>
              {product.region !== null && (
                <>
                  <dt>{t('publicGallery.region')}</dt>
                  <dd>{regionName(product.region, t)}</dd>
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
              <Icon icon={ArrowDownToLine} />
              {t('publicGallery.downloadImage')}
            </a>
            <p className="pg-note">{t('publicGallery.downloadNote')}</p>
          </aside>
        )}
      </div>
      {meaning !== null && (
        <div className="pg-viewer-meaning" role="region" aria-label={t('imageMeaning.what')} tabIndex={0}>
          <ImageMeaning meaning={meaning} />
        </div>
      )}
    </div>
  );
}
