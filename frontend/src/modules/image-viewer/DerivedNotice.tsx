// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, type ReactNode } from 'react';
import { Link } from 'react-router';

import type { ApiClient } from '../../api/client';
import type { ParentRef, ProductDetail } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { useI18n } from '../../i18n/useI18n';
import { galleryParams } from '../image-gallery/galleryView';
import { useSlotLabel } from '../image-enhancement/compositeText';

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
  /** The version is a colour image (task 251): it cannot be enhanced further, and the notice says so. */
  readonly colour?: boolean | undefined;
  /**
   * The parents of an RGB composition (task 104), red first, or of a composite (task 247), base first: the notice names and
   * links every one of them.
   */
  readonly parents?: readonly ParentRef[] | undefined;
  /** The "Edit" action of the version (task 273): opens the enhancement screen prefilled from its recipe. */
  readonly action?: ReactNode;
}

/** One parent of a composition or of a composite: its role or slot and the channel, read from the index, with a link to open it. */
function Parent({ parent, getProduct, context }: { readonly parent: ParentRef; readonly getProduct: ApiClient['getProduct']; readonly context: URLSearchParams }) {
  const { t, formatDateTime } = useI18n();
  const load = useCallback((signal: AbortSignal) => getProduct(parent.id, { signal }), [getProduct, parent.id]);
  const request = useRequest(load);
  const found = request.status === 'success' && request.data.id === parent.id ? request.data : null;
  const slotLabel = useSlotLabel();
  // A parent of an RGB composition has its role, one of a composite its slot (`base.red`, `top`).
  const role = parent.role === undefined ? slotLabel(parent.slot ?? '') : t(`imageEnhancement.composition.role.${parent.role}`);
  const detail =
    found === null
      ? null
      : [found.channel === null ? null : t('gallery.channel', { channel: found.channel }), formatDateTime(new Date(found.time), 'utc')]
          .filter((part): part is string => part !== null)
          .join(', ');
  return (
    <li data-role={parent.role} data-slot={parent.slot}>
      <strong>{role}</strong>
      {detail !== null && <span>{`: ${detail}`}</span>}{' '}
      <Link to={viewerLinkTo(context, parent.id)}>{t('viewer.derived.openParent', { role })}</Link>
    </li>
  );
}

/**
 * What an enhanced version is (task 096): a stored product made from a received one by a chain of operations,
 * with a link to that original. The original's own satellite, channel and time are read from the index, not
 * guessed from this version (which carries the same values, but the notice names the received image).
 * Where the original was received incomplete this says so instead of marking areas: the version has been
 * cropped or turned, so the areas of the original do not apply to it.
 */
export function DerivedNotice({ product, original, getProduct, context, colour = false, parents, action }: DerivedNoticeProps) {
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
  if (parents !== undefined && parents.length > 0) {
    // The slots of a composite name its parents; an RGB composition names them by role.
    const composite = parents.some((parent) => parent.slot !== undefined);
    return (
      <Alert tone="info" title={t(composite ? 'viewer.derived.compositeTitle' : 'viewer.derived.compositionTitle')}>
        <p>{t(composite ? 'viewer.derived.compositeOf' : 'viewer.derived.compositionOf')}</p>
        <ul className="viewer-parents" aria-label={t('viewer.derived.parents')}>
          {parents.map((parent) => (
            <Parent key={parent.slot ?? parent.role ?? parent.id} parent={parent} getProduct={getProduct} context={context} />
          ))}
        </ul>
        <p>{t(composite ? 'viewer.derived.compositeText' : 'viewer.derived.compositionText')}</p>
        {colour && <p>{t('viewer.derived.colour')}</p>}
        {action}
      </Alert>
    );
  }
  return (
    <Alert tone="info" title={t('viewer.derived.title')}>
      <p>{t('viewer.derived.of', { original: name })}</p>
      <p>{t('viewer.derived.text')}</p>
      {colour && <p>{t('viewer.derived.colour')}</p>}
      {product.status === 'incomplete' && <p>{t('viewer.derived.incomplete')}</p>}
      <Link className="button button-secondary button-small" to={viewerLinkTo(context, original)}>
        {t('viewer.derived.openOriginal')}
      </Link>
      {action}
    </Alert>
  );
}
