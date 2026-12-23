// SPDX-License-Identifier: GPL-3.0-or-later

import { Film, ImageOff } from 'lucide-react';
import { useEffect, useState } from 'react';
import { Link } from 'react-router';

import { previewUrl } from '../../api/products';
import type { LatestProduct, ProductStatus } from '../../api/types';
import { Badge, type Tone } from '../../components/Badge';
import { Card } from '../../components/Card';
import { Icon } from '../../components/Icon';
import { useUntitledName } from '../../components/productType';
import { useI18n } from '../../i18n/useI18n';
import { ANIMATION_PATH, animationSearch } from '../image-animation/series';
import { type DescribedChannel, localized } from '../product-catalog/catalogSearch';

/** Wait before a preview that was not ready is asked for once more, in milliseconds. */
export const PREVIEW_RETRY_DELAY_MS = 10_000;
/** A product is stale when its latest image is older than this many nominal repeat times. */
export const STALE_FACTOR = 2;
/** Where the viewer is (task 090). */
const VIEWER_PATH = '/image-viewer';

const STATUS_TONE: Readonly<Record<ProductStatus, Tone | undefined>> = {
  complete: 'success',
  incomplete: 'attention',
  in_progress: 'info',
  unknown: undefined,
  reduced: 'attention',
};

/** The age of `time` at `now`, in whole minutes; never negative. */
export function ageMinutes(time: string, now: number): number {
  return Math.max(0, Math.floor((now - Date.parse(time)) / 60_000));
}

/** Whether an image of this age is stale for a product that repeats every `repeatMinutes` (`null`: never). */
export function isStale(age: number, repeatMinutes: number | null): boolean {
  return repeatMinutes !== null && age > STALE_FACTOR * repeatMinutes;
}

/** The unit and size a relative age is told in. */
export function relativeParts(age: number): { readonly value: number; readonly unit: 'minute' | 'hour' | 'day' } {
  if (age < 60) return { value: age, unit: 'minute' };
  if (age < 48 * 60) return { value: Math.floor(age / 60), unit: 'hour' };
  return { value: Math.floor(age / (24 * 60)), unit: 'day' };
}

/**
 * The preview of a product in a box that has the proportion of the image from the first moment. A
 * preview that is not ready (or cannot be read) leaves the neutral placeholder and is asked for once
 * more after `PREVIEW_RETRY_DELAY_MS`; nothing is drawn in its place.
 */
function Preview({ product }: { readonly product: LatestProduct }) {
  const { t } = useI18n();
  const [attempt, setAttempt] = useState(0);
  const [waiting, setWaiting] = useState(false);
  const [failed, setFailed] = useState(false);
  const [loaded, setLoaded] = useState(false);

  useEffect(() => {
    if (!waiting) return undefined;
    const timer = window.setTimeout(() => {
      setAttempt(1);
      setWaiting(false);
    }, PREVIEW_RETRY_DELAY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [waiting]);

  const { width, height } = product;
  const known = width !== null && height !== null && width > 0 && height > 0;
  const placeholder = waiting || failed;
  return (
    <div
      className="latest-box"
      data-loaded={loaded && !placeholder}
      style={{ aspectRatio: known ? `${String(width)} / ${String(height)}` : '4 / 3' }}
    >
      {placeholder ? (
        <div className="thumb-placeholder">
          <Icon icon={ImageOff} />
          <span className="thumb-placeholder-text">{product.productType}</span>
          <span className="visually-hidden">{t('latestImages.noPreview')}</span>
        </div>
      ) : (
        <img
          key={attempt}
          className="latest-image"
          src={attempt === 0 ? previewUrl(product.id) : `${previewUrl(product.id)}?retry=1`}
          alt=""
          {...(known ? { width, height } : {})}
          loading="lazy"
          decoding="async"
          onLoad={() => {
            setLoaded(true);
          }}
          onError={() => {
            if (attempt === 0) setWaiting(true);
            else setFailed(true);
          }}
        />
      )}
    </div>
  );
}

interface LatestImageCardProps {
  readonly product: LatestProduct;
  /** The description of its channel in the product catalog, when the catalog has one. */
  readonly channel: DescribedChannel | null;
  /** The nominal repeat time of its product kind, in minutes; `null` when the catalog does not say. */
  readonly repeatMinutes: number | null;
  /** The current time, from the one timer of the page. */
  readonly now: number;
}

/**
 * The newest image of one product kind, channel and region: its preview, channel, region, time in
 * UTC, relative age, reception status and a "Stale" mark when it is older than twice the nominal
 * repeat time. The card is one link to the viewer.
 */
export function LatestImageCard({ product, channel, repeatMinutes, now }: LatestImageCardProps) {
  const { t, language, formatDateTime } = useI18n();
  const untitled = useUntitledName();
  const age = ageMinutes(product.time, now);
  const stale = isStale(age, repeatMinutes);
  const parts = relativeParts(age);
  const relative =
    age < 1
      ? t('latestImages.justNow')
      : new Intl.RelativeTimeFormat(language, { numeric: 'always' }).format(-parts.value, parts.unit);
  const channelText =
    product.rule !== undefined
      ? t('latestImages.rule', { rule: product.rule })
      : product.channel === null
        ? untitled(product)
        : t('latestImages.channel', { channel: product.channel });
  const shortName = channel === null || product.rule !== undefined ? null : localized(channel.shortName, language);
  const when = formatDateTime(new Date(product.time), 'utc');
  const name = [channelText, product.region ?? '', when].filter((p) => p !== '').join(', ');
  return (
    <li className="latest-item">
      <Card className="latest-card">
        <Link
          className="latest-link"
          to={{ pathname: VIEWER_PATH, search: `?product=${encodeURIComponent(product.id)}` }}
          aria-label={t('latestImages.open', { name })}
        >
          <Preview product={product} />
          <span className="latest-body">
            <span className="latest-title">
              {channelText}
              {shortName !== null && <span className="latest-channel"> {shortName}</span>}
            </span>
            {product.region !== null && <span className="latest-region">{product.region}</span>}
            <time className="latest-time" dateTime={product.time}>
              {when}
            </time>
            <span className="latest-age">{relative}</span>
            <span className="latest-meta">
              <Badge tone={STATUS_TONE[product.status]}>{t(`gallery.status.${product.status}`)}</Badge>
              {stale && repeatMinutes !== null && (
                <Badge tone="attention" title={t('latestImages.staleHint', { minutes: repeatMinutes })}>
                  {t('latestImages.stale')}
                </Badge>
              )}
            </span>
          </span>
        </Link>
        {product.satellite !== null && (
          <div className="latest-actions">
            <Link
              className="button button-secondary button-small"
              to={{ pathname: ANIMATION_PATH, search: animationSearch(product) }}
              aria-label={t('imageAnimation.animateProduct', { name })}
            >
              <Icon icon={Film} />
              {t('imageAnimation.animate')}
            </Link>
          </div>
        )}
      </Card>
    </li>
  );
}
