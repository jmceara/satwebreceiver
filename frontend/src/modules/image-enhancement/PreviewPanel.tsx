// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import { imageUrl } from '../../api/products';
import type { ProductDetail } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useImageContent } from '../../components/useImageContent';
import { useI18n } from '../../i18n/useI18n';
import type { PreviewState } from './usePreview';

/** What the stage shows. */
export const VIEWS = ['enhanced', 'original', 'side'] as const;
export type View = (typeof VIEWS)[number];

interface PreviewPanelProps {
  readonly product: ProductDetail;
  readonly preview: PreviewState & { readonly retry: () => void };
  readonly view: View;
  readonly onView: (view: View) => void;
  /** The longest side the original picture is asked at: 1024 or 2048, as the preview. */
  readonly side: number;
  readonly fetcher?: typeof fetch | undefined;
  readonly retryDelayMs?: number | undefined;
}

/**
 * The picture of the chain next to the original (task 096). The preview is a reduced 8-bit picture made on the
 * server from the original; the stored version keeps the bit depth the image was transmitted with, and the screen
 * says so. Enhanced, original or both side by side; with no step in the chain the enhanced picture is the original.
 * The original is read, never written.
 */
export function PreviewPanel({ product, preview, view, onView, side, fetcher, retryDelayMs }: PreviewPanelProps) {
  const { t, formatNumber } = useI18n();
  const modesId = useId();
  const original = useImageContent(imageUrl(product.id, side), { fetcher, retryDelayMs });
  const originalUrl = original.status === 'ready' ? original.objectUrl : null;
  const describe = (label: string) =>
    `${label}: ${[product.satellite, product.channel, product.region].filter((part): part is string => part !== null).join(', ')}`;
  const idle = preview.status === 'idle';
  // With no step the enhanced picture is the original.
  const enhancedUrl = idle ? originalUrl : (preview.picture?.url ?? null);
  const meta = preview.picture?.meta ?? null;
  // A chain that ends in a colour step answers a colour picture (3 or 4 channels).
  const colour = !idle && meta !== null && meta.channels >= 3;

  const originalImage =
    originalUrl === null ? (
      original.status === 'error' ? (
        <Alert tone="error">{t('imageEnhancement.preview.originalError')}</Alert>
      ) : (
        <LoadingIndicator />
      )
    ) : (
      <img className="enhance-image" src={originalUrl} alt={describe(t('imageEnhancement.preview.original'))} />
    );
  const enhancedImage =
    enhancedUrl === null ? (
      preview.status === 'error' || preview.status === 'busy' || preview.status === 'paused' ? null : <LoadingIndicator />
    ) : (
      <img
        className="enhance-image"
        src={enhancedUrl}
        alt={describe(t(idle ? 'imageEnhancement.preview.originalNoChain' : 'imageEnhancement.preview.enhanced'))}
        data-state={preview.status}
      />
    );
  const labels: Record<View, string> = {
    enhanced: t('imageEnhancement.view.enhanced'),
    original: t('imageEnhancement.view.original'),
    side: t('imageEnhancement.view.side'),
  };

  return (
    <Card>
      <CardHeader title={t('imageEnhancement.preview.title')} subtitle={t('imageEnhancement.preview.subtitle')} />
      <CardBody>
        <div className="enhance-controls">
          <div className="comparison-modes" role="radiogroup" aria-label={t('imageEnhancement.view.label')}>
            {VIEWS.map((option) => (
              <label key={option} className="comparison-mode">
                <input
                  type="radio"
                  name={modesId}
                  value={option}
                  checked={view === option}
                  onChange={() => {
                    onView(option);
                  }}
                />
                <span>{labels[option]}</span>
              </label>
            ))}
          </div>
          {colour && (
            <Badge tone="info" dot={false}>
              {t('imageEnhancement.preview.colourBadge')}
            </Badge>
          )}
          {preview.status === 'loading' && (
            <span className="enhance-working" role="status">
              {t('imageEnhancement.preview.working')}
            </span>
          )}
        </div>
        {preview.status === 'busy' && (
          <Alert tone="attention" title={t('imageEnhancement.preview.busyTitle')}>
            {t('imageEnhancement.preview.busyText', { seconds: preview.retryInSeconds })}
          </Alert>
        )}
        {preview.status === 'paused' && <Alert tone="attention">{t('imageEnhancement.preview.paused')}</Alert>}
        {preview.status === 'error' &&
          (preview.error.code === 'image.invalid_chain' ? (
            <Alert tone="attention">{t('imageEnhancement.preview.invalidChain')}</Alert>
          ) : (
            <ErrorBlock error={preview.error} onRetry={preview.retry} />
          ))}
        <div className={view === 'side' ? 'enhance-stage enhance-stage-side' : 'enhance-stage'}>
          {view !== 'original' && (
            <figure className="enhance-figure">
              <figcaption>{t(idle ? 'imageEnhancement.preview.originalNoChain' : 'imageEnhancement.preview.enhanced')}</figcaption>
              {enhancedImage}
            </figure>
          )}
          {view !== 'enhanced' && (
            <figure className="enhance-figure">
              <figcaption>{t('imageEnhancement.preview.original')}</figcaption>
              {originalImage}
            </figure>
          )}
        </div>
        <ul className="enhance-notes">
          {idle && <li>{t('imageEnhancement.preview.emptyChain')}</li>}
          {meta !== null && !idle && (
            <li>
              {t('imageEnhancement.preview.size', {
                width: formatNumber(meta.width),
                height: formatNumber(meta.height),
                sourceWidth: formatNumber(meta.sourceWidth),
                sourceHeight: formatNumber(meta.sourceHeight),
              })}
              {meta.reduced ? ` ${t('imageEnhancement.preview.reduced')}` : ''}
            </li>
          )}
          {colour && <li>{t('imageEnhancement.preview.colourNote')}</li>}
          {!idle && !colour && <li>{t('imageEnhancement.preview.depth', { bits: meta?.bitDepth ?? product.bitDepth ?? 8 })}</li>}
          <li>{t('imageEnhancement.preview.untouched')}</li>
        </ul>
        {original.status === 'error' && (
          <Button size="small" onClick={original.reload}>
            {t('errorBlock.retry')}
          </Button>
        )}
      </CardBody>
    </Card>
  );
}
