// SPDX-License-Identifier: GPL-3.0-or-later

import { INVALID_RECIPE, MISMATCH, UNAVAILABLE, type CompositeModeType } from '../../api/composite';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import type { PreviewState } from './usePreview';

interface CompositePreviewProps {
  readonly preview: PreviewState & { readonly retry: () => void };
  /** The mode of the recipe chosen; `null` while none is chosen. */
  readonly mode: CompositeModeType | null;
  /** The name of the recipe, for the description of the picture. */
  readonly title: string | null;
  /** The files of the scan are being looked for. */
  readonly resolving: boolean;
  /** The scan gives every slot a file. */
  readonly complete: boolean;
  /** A value is not valid yet, so nothing is asked for. */
  readonly paused: boolean;
}

/**
 * The picture of the composite (task 247): the two renditions, reduced to a screen, combined by the mode of the recipe on the
 * server. Nothing is stored by looking at it; the stored composite is made from the full originals. A day/night merge of an
 * image that has no navigation is a state of its own, not a failure of the server.
 */
export function CompositePreview({ preview, mode, title, resolving, complete, paused }: CompositePreviewProps) {
  const { t, formatNumber } = useI18n();
  const meta = preview.picture?.meta ?? null;
  const idle = preview.status === 'idle';
  let waiting: string | null = null;
  if (idle) {
    if (mode === null) waiting = t('imageEnhancement.composite.preview.needRecipe');
    else if (!resolving && !complete) waiting = t('imageEnhancement.composite.preview.needSources');
  }
  const image =
    preview.picture === null ? (
      preview.status === 'loading' || (idle && resolving) ? (
        <LoadingIndicator />
      ) : null
    ) : (
      <img
        className="enhance-image"
        src={preview.picture.url}
        alt={t('imageEnhancement.composite.preview.alt', {
          title: title ?? '',
        })}
        data-state={preview.status}
      />
    );
  const failure = preview.status === 'error' ? preview.error : null;
  return (
    <Card>
      <CardHeader title={t('imageEnhancement.composite.preview.title')} subtitle={t('imageEnhancement.composite.preview.subtitle')} />
      <CardBody>
        <div className="enhance-controls">
          {mode !== null && (
            <Badge tone="info" dot={false}>
              {t(`imageEnhancement.composite.preview.badge.${mode}`)}
            </Badge>
          )}
          {meta !== null && meta.channels === 4 && <Badge dot={false}>{t('imageEnhancement.versions.channels.4')}</Badge>}
          {preview.status === 'loading' && (
            <span className="enhance-working" role="status">
              {t('imageEnhancement.composite.preview.working')}
            </span>
          )}
        </div>
        {waiting !== null && <Alert tone="info">{waiting}</Alert>}
        {preview.status === 'busy' && (
          <Alert tone="attention" title={t('imageEnhancement.preview.busyTitle')}>
            {t('imageEnhancement.preview.busyText', {
              seconds: preview.retryInSeconds,
            })}
          </Alert>
        )}
        {paused && <Alert tone="attention">{t('imageEnhancement.composite.preview.paused')}</Alert>}
        {failure !== null &&
          (failure.code === INVALID_RECIPE ? (
            <Alert tone="attention">{t('imageEnhancement.composite.preview.invalidRecipe')}</Alert>
          ) : failure.code === MISMATCH ? (
            <Alert tone="attention">{t('imageEnhancement.composite.preview.mismatch')}</Alert>
          ) : failure.code === UNAVAILABLE ? (
            <Alert tone="info" title={t('imageEnhancement.composite.preview.unavailableTitle')}>
              <p>{t('imageEnhancement.composite.preview.unavailableText')}</p>
              <p className="enhance-note">
                {t('imageEnhancement.composite.preview.unavailableDetail', {
                  message: failure.message,
                })}
              </p>
            </Alert>
          ) : (
            <ErrorBlock error={failure} onRetry={preview.retry} />
          ))}
        {image !== null && (
          <figure className="enhance-figure">
            <figcaption>{t('imageEnhancement.composite.preview.caption')}</figcaption>
            {image}
          </figure>
        )}
        <ul className="enhance-notes">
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
          <li>{t('imageEnhancement.composite.preview.note')}</li>
          <li>{t('imageEnhancement.preview.untouched')}</li>
        </ul>
      </CardBody>
    </Card>
  );
}
