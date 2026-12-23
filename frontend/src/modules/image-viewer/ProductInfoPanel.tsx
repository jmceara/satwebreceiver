// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import type { ProductDetail, ProductStatus } from '../../api/types';
import { Badge, type Tone } from '../../components/Badge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { formatBytes } from '../../components/bytes';
import { completenessText } from '../../components/completeness';
import type { LoadedImage } from '../../components/ImageViewer';
import { useProductTypeLabel } from '../../components/productType';
import { StateBadge } from '../../components/StateBadge';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import type { DescribedChannel } from '../product-catalog/catalogSearch';
import { ChannelInfo } from '../product-catalog/ChannelInfo';

/** The product type the GOES-R plugin gives to ABI images. */
const ABI_IMAGE_TYPE = 'image-abi';

const STATUS_TONE: Readonly<Record<ProductStatus, Tone | undefined>> = {
  complete: 'success',
  incomplete: 'attention',
  in_progress: 'info',
  unknown: undefined,
  reduced: 'attention',
};

function Fact({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="viewer-fact">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** The parameters of a reduction in words (task 224). */
function reductionText(t: ReturnType<typeof useI18n>['t'], reduction: NonNullable<ProductDetail['reduction']>): string {
  const divisor = String(reduction.scaleDivisor);
  if (reduction.encoding === 'webpLossless') return t('viewer.info.reductionLossless', { divisor });
  const quality = String(reduction.quality ?? 0);
  return reduction.scaleDivisor === 1
    ? t('viewer.info.reductionJpegFull', { quality })
    : t('viewer.info.reductionJpeg', { divisor, quality });
}

/**
 * The product information beside the image: what the index holds about the product, as the server
 * answered it. Nothing is computed here except formatting; a value the product does not carry is
 * "—", never zero. When the picture shown is a display rendition it says so, with the dimensions and
 * the depth of the original, so a rendition is never taken for the original.
 */
export function ProductInfoPanel({
  product,
  shown,
  channel = null,
}: {
  readonly product: ProductDetail;
  /** What the viewer has on screen, once it is loaded. */
  readonly shown: LoadedImage | null;
  /** The catalog description of the channel of the product (task 218); none when the catalog does not describe it. */
  readonly channel?: DescribedChannel | null | undefined;
}) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const typeLabel = useProductTypeLabel();
  const dimensions = (width: number | null, height: number | null) =>
    width !== null && height !== null ? `${formatNumber(width)} × ${formatNumber(height)}` : null;
  // An ABI image is one channel (or one derived quantity) in greyscale; the colour product is not built yet.
  const isAbiImage = product.media === 'image' && product.productType === ABI_IMAGE_TYPE;
  const received = completenessText(t, formatNumber, product.status, product.completeness);
  const originalSize = dimensions(product.widthPx, product.heightPx);
  const original =
    originalSize === null
      ? null
      : `${originalSize} px, ${
          product.bitDepth === null
            ? t('viewer.info.depthUnknown')
            : t('viewer.info.bits', { count: formatNumber(product.bitDepth) })
        }`;

  return (
    <>
      <Card>
        <CardHeader title={t('viewer.info.title')} level={2} />
        <CardBody>
          <dl className="viewer-facts">
            <Fact label={t('viewer.info.satellite')}>
              <Value value={product.satellite} />
            </Fact>
            {product.relayedVia !== undefined && (
              <Fact label={t('viewer.info.relayedVia')}>
                <span>{product.relayedVia}</span>
                <span className="value">
                  {t('viewer.info.relayedViaText', { satellite: product.relayedVia, own: product.satellite ?? t('gallery.unknown') })}
                </span>
              </Fact>
            )}
            <Fact label={t('viewer.info.channel')}>
              <Value value={product.channel} />
            </Fact>
            <Fact label={t('viewer.info.dateTime')}>
              <time dateTime={product.time} className="value">
                {formatDateTime(new Date(product.time), 'utc')}
              </time>
              {product.timeFromReception && <span className="value-mark">{t('viewer.info.timeFromReception')}</span>}
            </Fact>
            <Fact label={t('viewer.info.region')}>
              <Value value={product.region} />
            </Fact>
            <Fact label={t('viewer.info.productType')}>
              <Value value={typeLabel(product.productType)} />
            </Fact>
            {isAbiImage && (
              <Fact label={t('viewer.info.imageKind')}>
                <span>{product.channel === null ? t('viewer.info.kindNoChannel') : t('viewer.info.kindSingleChannel')}</span>
              </Fact>
            )}
            {isAbiImage && (
              <Fact label={t('viewer.info.colourProduct')}>
                <StateBadge state="Available" />
                <span className="value">{t('viewer.info.colourProductText')}</span>
              </Fact>
            )}
            {product.rule !== undefined && (
              <Fact label={t('viewer.info.rule')}>
                <span className="value">{t('viewer.info.ruleText', { rule: product.rule })}</span>
              </Fact>
            )}
            <Fact label={t('viewer.info.format')}>
              <Value value={product.format === null ? null : product.format.toUpperCase()} />
            </Fact>
            <Fact label={t('viewer.info.dimensions')}>
              <Value value={dimensions(product.widthPx, product.heightPx)} unit="px" />
            </Fact>
            <Fact label={t('viewer.info.bitDepth')}>
              <Value value={product.bitDepth} unit="bit" />
            </Fact>
            <Fact label={t('viewer.info.size')}>
              <Value value={formatBytes(product.sizeBytes, formatNumber)} />
            </Fact>
            <Fact label={t('viewer.info.status')}>
              <Badge tone={STATUS_TONE[product.status]}>{t(`gallery.status.${product.status}`)}</Badge>
            </Fact>
            {product.reduction !== undefined && (
              <Fact label={t('viewer.info.reduction')}>
                <span>{reductionText(t, product.reduction)}</span>
                <span className="value">
                  {t('viewer.info.reductionOriginal', {
                    width: formatNumber(product.reduction.previous.widthPx),
                    height: formatNumber(product.reduction.previous.heightPx),
                    size: formatBytes(product.reduction.previous.sizeBytes, formatNumber),
                  })}
                </span>
              </Fact>
            )}
            {received !== null && (
              <Fact label={t('viewer.info.completeness')}>
                <span>{received}</span>
              </Fact>
            )}
            <Fact label={t('viewer.info.shown')}>
              {shown === null || shown.variant === null ? (
                <Value value={null} />
              ) : shown.variant === 'original' ? (
                <span>{t('viewer.info.shownOriginal')}</span>
              ) : shown.variant === 'preview' ? (
                <span>{t('viewer.info.shownPreview')}</span>
              ) : shown.variant === 'partial-rendition' ? (
                <span>{t('viewer.info.shownPartial')}</span>
              ) : (
                <>
                  <span>{t('viewer.info.shownRendition')}</span>
                  <span className="value">
                    {t('viewer.info.renditionDetail', {
                      shown: dimensions(shown.width, shown.height) ?? '',
                      original: original ?? t('viewer.info.originalUnknown'),
                    })}
                  </span>
                </>
              )}
            </Fact>
          </dl>
        </CardBody>
      </Card>
      {channel !== null && (
        <Card>
          <CardHeader title={t('productCatalog.aboutChannel')} level={2} />
          <CardBody>
            <ChannelInfo channel={channel} />
          </CardBody>
        </Card>
      )}
    </>
  );
}
