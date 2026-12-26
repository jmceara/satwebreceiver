// SPDX-License-Identifier: GPL-3.0-or-later

import { ImageOff } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link, type To } from 'react-router';

import type { ProductItem, ProductStatus } from '../api/types';
import { useI18n } from '../i18n/useI18n';
import { Badge, type Tone } from './Badge';
import { completenessText } from './completeness';
import { ExportMenu, type ExportApi } from './ExportMenu';
import { Icon } from './Icon';
import { ProgressPicture } from './ProgressPicture';
import { useProductTypeLabel, useUntitledName } from './productType';

/** Times a thumbnail that is not ready yet is asked for again, before the placeholder stays. */
export const THUMBNAIL_RETRIES = 5;
/** Wait between two attempts, in milliseconds. */
export const THUMBNAIL_RETRY_DELAY_MS = 2_000;

/** Address of the thumbnail of a product. */
export function thumbnailUrl(id: string): string {
  return `/api/v1/products/${encodeURIComponent(id)}/thumbnail`;
}

/**
 * Address of the image of a product as the browser can show it: the stored GIF, JPEG or PNG
 * as it is, or the display rendition. It stands in for a thumbnail the server will never make
 * (a graphic that is not a grayscale PNG).
 */
export function contentUrl(id: string): string {
  return `/api/v1/products/${encodeURIComponent(id)}/image`;
}

const STATUS_TONE: Readonly<Record<ProductStatus, Tone | undefined>> = {
  complete: 'success',
  incomplete: 'attention',
  in_progress: 'info',
  unknown: undefined,
  reduced: 'attention',
};

/**
 * The thumbnail of a product in a box of fixed proportion, so the layout does not move when it
 * loads. The server answers "not ready" while it makes the thumbnail: the image is asked for again
 * a few times, then a neutral placeholder with the product type stays. Nothing is drawn in its place.
 */
export function ThumbnailImage({ product }: { readonly product: ProductItem }) {
  const { t } = useI18n();
  const typeLabel = useProductTypeLabel();
  const [attempt, setAttempt] = useState(0);
  const [waiting, setWaiting] = useState(false);
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState(false);

  // After a "not ready" answer the image is asked for again, once the delay has passed.
  useEffect(() => {
    if (!waiting) return undefined;
    const timer = window.setTimeout(() => {
      setAttempt((n) => n + 1);
      setWaiting(false);
    }, THUMBNAIL_RETRY_DELAY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [waiting]);

  // After the thumbnail has not come, the image itself is tried once; the browser scales it down.
  const [original, setOriginal] = useState(false);

  const retry = () => {
    if (original) setFailed(true);
    else if (attempt >= THUMBNAIL_RETRIES) setOriginal(true);
    else setWaiting(true);
  };

  return (
    <div className="thumb-box" data-loaded={loaded && !failed}>
      {failed ? (
        <div className="thumb-placeholder">
          <Icon icon={ImageOff} />
          <span className="thumb-placeholder-text">{typeLabel(product.productType)}</span>
          <span className="visually-hidden">{t('gallery.noPreview')}</span>
        </div>
      ) : (
        <ProgressPicture
          key={original ? 'original' : attempt}
          className="thumb-image"
          data-source={original ? 'original' : 'thumbnail'}
          src={original ? contentUrl(product.id) : attempt === 0 ? thumbnailUrl(product.id) : `${thumbnailUrl(product.id)}?retry=${String(attempt)}`}
          // The text of the card next to it says what the image is: an empty alternative avoids
          // reading it twice (the name of the link is its visible text).
          alt=""
          lazy
          decoding="async"
          onLoad={() => {
            setLoaded(true);
          }}
          onError={retry}
        />
      )}
    </div>
  );
}

/** The selection of a card for the comparison (task 172): the box is checked, or is refused when the selection is full. */
export interface CardSelection {
  readonly selected: boolean;
  /** The selection is full and this card is not in it: the box cannot be checked. */
  readonly disabled: boolean;
  readonly onToggle: () => void;
}

interface ThumbnailCardProps {
  readonly product: ProductItem;
  /** Where activating the card goes: the viewer, with the product identifier. */
  readonly to: To;
  /** The short name of the channel from the product catalog (task 218), when it describes it. */
  readonly channelName?: string | null | undefined;
  /** The download menu of the card (task 095), when the application can answer it. */
  readonly exportApi?: ExportApi | undefined;
  /** Present in selection mode: a box that marks the card for the comparison (task 172). */
  readonly selection?: CardSelection | undefined;
}

/**
 * A product of the gallery: its thumbnail, satellite, channel, date and time in UTC (the zone is
 * written next to the time), product type and reception status. The card is one link; the download menu
 * (task 095) sits below it, so the link stays one target.
 */
export function ThumbnailCard({ product, to, channelName = null, exportApi, selection }: ThumbnailCardProps) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const typeLabel = useProductTypeLabel();
  const untitled = useUntitledName();
  const unknown = t('gallery.unknown');
  // Without a channel the product is named by its title, else by its product type (task 270).
  const channelText = product.channel === null ? untitled(product) : t('gallery.channel', { channel: product.channel });
  const received = completenessText(t, formatNumber, product.status, product.completeness);
  const when = formatDateTime(new Date(product.time), 'utc');
  return (
    <li className="thumb-card" data-selected={selection === undefined ? undefined : selection.selected ? 'true' : 'false'}>
      {selection !== undefined && (
        <label className="thumb-select">
          <input
            type="checkbox"
            checked={selection.selected}
            disabled={selection.disabled && !selection.selected}
            aria-label={t('comparison.selectCard', {
              name: [product.satellite ?? unknown, channelText, when].join(', '),
            })}
            onChange={selection.onToggle}
          />
          <span>{t('comparison.select')}</span>
        </label>
      )}
      <Link className="thumb-link" to={to}>
        <ThumbnailImage product={product} />
        <span className="thumb-body">
          <span className="thumb-title">
            {product.satellite ?? unknown}
            <span className="thumb-sep"> · </span>
            {channelText}
            {channelName !== null && <span className="thumb-channel"> {channelName}</span>}
          </span>
          {product.relayedVia !== undefined && (
            <span className="thumb-note">{t('gallery.relayedVia', { satellite: product.relayedVia })}</span>
          )}
          {product.region !== null && <span className="thumb-region">{product.region}</span>}
          <time className="thumb-time" dateTime={product.time}>
            {when}
          </time>
          {product.timeFromReception && <span className="thumb-note">{t('gallery.timeFromReception')}</span>}
          <span className="thumb-meta">
            <span className="thumb-type">{typeLabel(product.productType)}</span>
            {product.derivedFrom !== undefined && <Badge tone="identity">{t('gallery.enhancedBadge')}</Badge>}
            {product.rule !== undefined && <Badge tone="info">{t('gallery.ruleBadge', { rule: product.rule })}</Badge>}
            <Badge tone={STATUS_TONE[product.status]}>{t(`gallery.status.${product.status}`)}</Badge>
          </span>
          {received !== null && <span className="thumb-completeness">{received}</span>}
        </span>
      </Link>
      {exportApi !== undefined && (
        <ExportMenu
          id={product.id}
          api={exportApi}
          name={[product.satellite ?? unknown, channelText, when].join(', ')}
        />
      )}
    </li>
  );
}
