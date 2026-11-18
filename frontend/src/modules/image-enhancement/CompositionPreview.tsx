// SPDX-License-Identifier: GPL-3.0-or-later

import { ROLES, type Resolution, type Role } from '../../api/composition';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import type { RoleLabel } from './CompositionRoles';
import type { PreviewState } from './usePreview';

interface CompositionPreviewProps {
  readonly preview: PreviewState & { readonly retry: () => void };
  /** The channels of the three roles, `null` where a role has none yet. */
  readonly channels: Readonly<Record<Role, string>> | null;
  readonly resolution: Resolution | null;
  /** The resolution is on its way. */
  readonly resolving: boolean;
  /** A value of a chain is not valid yet, so nothing is asked for. */
  readonly paused: boolean;
  readonly roleLabel: RoleLabel;
}

/**
 * The picture of the composition (task 104): the three sources reduced to a screen, each through its steps, merged into
 * one 8-bit RGB picture on the server. The roles are named beside it with their channels. Nothing is stored by looking at
 * it; the stored composition is made from the full originals.
 */
export function CompositionPreview({ preview, channels, resolution, resolving, paused, roleLabel }: CompositionPreviewProps) {
  const { t, formatNumber } = useI18n();
  const meta = preview.picture?.meta ?? null;
  const description = channels === null ? null : ROLES.map((role) => `${roleLabel(role)}: ${t('gallery.channel', { channel: channels[role] })}`).join(', ');
  const idle = preview.status === 'idle';
  let waiting: string | null = null;
  if (idle) {
    waiting =
      channels === null
        ? t('imageEnhancement.composition.preview.needChannels')
        : resolving
          ? null
          : resolution?.complete === true
            ? null
            : t('imageEnhancement.composition.preview.needSources');
  }
  const image =
    preview.picture === null ? (
      preview.status === 'loading' || (idle && resolving) ? <LoadingIndicator /> : null
    ) : (
      <img
        className="enhance-image"
        src={preview.picture.url}
        alt={t('imageEnhancement.composition.preview.alt', { roles: description ?? '' })}
        data-state={preview.status}
      />
    );
  return (
    <Card>
      <CardHeader title={t('imageEnhancement.composition.preview.title')} subtitle={t('imageEnhancement.composition.preview.subtitle')} />
      <CardBody>
        <div className="enhance-controls">
          <Badge tone="info" dot={false}>
            {t('imageEnhancement.composition.preview.badge')}
          </Badge>
          {preview.status === 'loading' && (
            <span className="enhance-working" role="status">
              {t('imageEnhancement.composition.preview.working')}
            </span>
          )}
        </div>
        {waiting !== null && <Alert tone="info">{waiting}</Alert>}
        {preview.status === 'busy' && (
          <Alert tone="attention" title={t('imageEnhancement.preview.busyTitle')}>
            {t('imageEnhancement.preview.busyText', { seconds: preview.retryInSeconds })}
          </Alert>
        )}
        {paused && <Alert tone="attention">{t('imageEnhancement.composition.preview.paused')}</Alert>}
        {preview.status === 'error' &&
          (preview.error.code === 'image.invalid_recipe' ? (
            <Alert tone="attention">{t('imageEnhancement.composition.preview.invalidRecipe')}</Alert>
          ) : preview.error.code === 'image.composition_mismatch' ? (
            <Alert tone="attention">{t('imageEnhancement.composition.preview.mismatch')}</Alert>
          ) : (
            <ErrorBlock error={preview.error} onRetry={preview.retry} />
          ))}
        {image !== null && (
          <figure className="enhance-figure">
            <figcaption>{t('imageEnhancement.composition.preview.caption')}</figcaption>
            {image}
          </figure>
        )}
        {channels !== null && (
          <ul className="enhance-notes composition-roles-legend" aria-label={t('imageEnhancement.composition.preview.legend')}>
            {ROLES.map((role) => (
              <li key={role}>
                {roleLabel(role)}: {t('gallery.channel', { channel: channels[role] })}
              </li>
            ))}
          </ul>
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
          <li>{t('imageEnhancement.composition.preview.note')}</li>
          <li>{t('imageEnhancement.preview.untouched')}</li>
        </ul>
      </CardBody>
    </Card>
  );
}
