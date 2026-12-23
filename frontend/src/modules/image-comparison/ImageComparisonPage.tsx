// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowLeft, ArrowLeftRight, ImageOff } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import { isApiClientError } from '../../api/errors';
import type { ProductCoverage, ProductDetail, ProductStatus } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Badge, type Tone } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { ImageComparator, type ComparedImage } from '../../components/ImageComparator';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Switch } from '../../components/Switch';
import { useViewTransform } from '../../components/useViewTransform';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { VIEWER_PATH } from '../image-gallery/ImageGalleryPage';
import { galleryParams } from '../image-gallery/galleryView';
import { GALLERY_PATH } from '../image-viewer/ImageViewerPage';
import { COMPARE_MODES, comparisonSearch, IDENTIFIER, parseComparison, sameDimensions, type CompareMode } from './comparison';
import { CompareInAnimation, type CompareInAnimationApi, compareServicesOf } from './CompareInAnimation';
import { ImagePicker, type PickerApi, type PickerBase } from './ImagePicker';
import { useOpacity } from './useOpacity';

/** What the comparison needs from the application. */
export interface ComparisonServices {
  readonly api: Pick<ApiClient, 'getProduct'> &
    Partial<Pick<ApiClient, 'getProducts' | 'getProductCoverage'>> &
    CompareInAnimationApi;
  /** The live channel of the progress of a comparison job (task 250); without it the job is read every two seconds. */
  readonly socket?: Pick<SocketClient, 'subscribe'> | undefined;
  /** Replaces the two seconds between two readings of a job (tests). */
  readonly pollMs?: number | undefined;
  /** Replaces `fetch` for the images (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again (tests). */
  readonly retryDelayMs?: number | undefined;
}

const APPLICATION_SERVICES: ComparisonServices = { api, socket };

const STATUS_TONE: Readonly<Record<ProductStatus, Tone | undefined>> = {
  complete: 'success',
  incomplete: 'attention',
  in_progress: 'info',
  unknown: undefined,
  reduced: 'attention',
};

type SideState =
  | { readonly status: 'absent' }
  | { readonly status: 'missing' }
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown; readonly reload: () => void }
  | { readonly status: 'ready'; readonly product: ProductDetail; readonly coverage: ProductCoverage | null };

/** One side of the comparison: its product and, when it is incomplete, what was received. An identifier that is not one is "not found" without asking the server. */
function useSide(services: ComparisonServices, id: string | null): SideState {
  const valid = id !== null && IDENTIFIER.test(id);
  const loadProduct = useCallback(
    (signal: AbortSignal): Promise<ProductDetail | null> =>
      valid ? services.api.getProduct(id, { signal }) : Promise.resolve(null),
    [services.api, valid, id],
  );
  const request = useRequest(loadProduct);
  const getCoverage = services.api.getProductCoverage;
  const product = request.status === 'success' && request.data !== null && request.data.id === id ? request.data : null;
  const wantsCoverage = getCoverage !== undefined && product !== null && (product.status === 'incomplete' || product.status === 'in_progress');
  const loadCoverage = useCallback(
    (signal: AbortSignal): Promise<ProductCoverage | null> =>
      wantsCoverage && id !== null ? getCoverage(id, { signal }) : Promise.resolve(null),
    [wantsCoverage, getCoverage, id],
  );
  const coverageRequest = useRequest(loadCoverage);
  if (id === null) return { status: 'absent' };
  if (!valid) return { status: 'missing' };
  if (request.status === 'error') {
    const missing = isApiClientError(request.error) && (request.error.status === 404 || request.error.code === 'image.invalid_identifier');
    return missing ? { status: 'missing' } : { status: 'error', error: request.error, reload: request.reload };
  }
  if (product === null || (wantsCoverage && coverageRequest.status === 'loading' && coverageRequest.data === null)) return { status: 'loading' };
  return { status: 'ready', product, coverage: wantsCoverage ? coverageRequest.data : null };
}

function gapsOf(side: SideState): ComparedImage['gaps'] {
  if (side.status !== 'ready' || side.coverage === null) return null;
  const { coverage } = side;
  if (!coverage.known || coverage.widthPx === null || coverage.heightPx === null || coverage.missingRegions.length === 0) return null;
  return { regions: coverage.missingRegions, width: coverage.widthPx, height: coverage.heightPx, complete: coverage.regionsComplete };
}

interface IdentityProps {
  readonly label: 'A' | 'B';
  readonly side: SideState;
  readonly context: URLSearchParams;
}

/** Which image this is: its letter, then satellite, channel, date and time (UTC), status and size, always in text. */
function Identity({ label, side, context }: IdentityProps) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const back = galleryParams(context).toString();
  const letter = <span className="comparison-letter" aria-hidden="true">{label}</span>;
  let body;
  if (side.status === 'ready') {
    const { product } = side;
    const unknown = t('gallery.unknown');
    const open = new URLSearchParams(back);
    open.set('product', product.id);
    body = (
      <>
        <div className="comparison-id-head">
          {letter}
          <span className="comparison-id-title">
            {product.satellite ?? unknown} · {product.channel === null ? unknown : t('gallery.channel', { channel: product.channel })}
          </span>
          <Badge tone={STATUS_TONE[product.status]}>{t(`gallery.status.${product.status}`)}</Badge>
        </div>
        {product.region !== null && <p className="comparison-id-line">{product.region}</p>}
        <p className="comparison-id-line">
          <time dateTime={product.time}>{formatDateTime(new Date(product.time), 'utc')}</time>
          {product.timeFromReception && ` (${t('gallery.timeFromReception')})`}
        </p>
        <p className="comparison-id-line">
          {product.widthPx !== null && product.heightPx !== null ? (
            <span className="comparison-size">{t('comparison.size', { width: formatNumber(product.widthPx), height: formatNumber(product.heightPx) })}</span>
          ) : (
            t('comparison.sizeUnknown')
          )}
        </p>
        <Link className="button button-secondary button-small" to={{ pathname: VIEWER_PATH, search: `?${open.toString()}` }}>
          {t('comparison.openIn', { label })}
        </Link>
      </>
    );
  } else if (side.status === 'loading') {
    body = (
      <>
        <div className="comparison-id-head">{letter}</div>
        <LoadingIndicator />
      </>
    );
  } else if (side.status === 'error') {
    body = (
      <>
        <div className="comparison-id-head">{letter}</div>
        <ErrorBlock error={side.error} onRetry={side.reload} />
      </>
    );
  } else {
    body = (
      <>
        <div className="comparison-id-head">
          {letter}
          <span className="comparison-id-title">{t('comparison.notFoundTitle', { label })}</span>
        </div>
        <p className="comparison-id-line">{side.status === 'absent' ? t('comparison.notChosen') : t('comparison.notFoundText')}</p>
      </>
    );
  }
  return (
    <Card>
      <CardBody>
        <section className="comparison-id" aria-label={t('comparison.detailsOf', { label })}>
          {body}
        </section>
      </CardBody>
    </Card>
  );
}

/** The text alternative of an image of the comparison, from the product information only. */
function describe(label: string, product: ProductDetail, t: ReturnType<typeof useI18n>['t'], when: string): string {
  const parts = [
    product.satellite,
    product.channel === null ? null : t('gallery.channel', { channel: product.channel }),
    product.region,
    when,
    t(`gallery.status.${product.status}`),
  ].filter((part): part is string => part !== null);
  return `${t('comparison.imageLabel', { label })}: ${parts.join(', ')}`;
}

/**
 * The Image Comparison screen (task 172): two images, chosen in the gallery or in the viewer, side by
 * side, behind a swipe divider or one at a time, with zoom and pan that apply to both. The two
 * identifiers and the mode are in the address (`?a=<id>&b=<id>&mode=swipe`), so a reload, back and
 * forward or a copied address restore the comparison. Swipe and alternate need images of the same pixel
 * size; the alignment is by pixel position, not geographic. Comparing never writes an image.
 */
export function ImageComparisonPage({ services = APPLICATION_SERVICES }: { readonly services?: ComparisonServices }) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const [params, setParams] = useSearchParams();
  const state = parseComparison(params);
  const sideA = useSide(services, state.a);
  const sideB = useSide(services, state.b);
  const viewA = useViewTransform();
  const viewB = useViewTransform();
  const [split, setSplit] = useState(50);
  const compareServices = useMemo(
    () => compareServicesOf(services.api, services.socket, services.pollMs),
    [services.api, services.socket, services.pollMs],
  );
  const [showing, setShowing] = useState(0);
  const [choosing, setChoosing] = useState<'a' | 'b' | null>(null);
  const reasonId = useId();

  const productA = sideA.status === 'ready' ? sideA.product : null;
  const productB = sideB.status === 'ready' ? sideB.product : null;
  const { setImage: setImageA } = viewA;
  const { setImage: setImageB } = viewB;
  const aKey = productA === null ? null : `${productA.id}:${String(productA.widthPx)}:${String(productA.heightPx)}`;
  const bKey = productB === null ? null : `${productB.id}:${String(productB.widthPx)}:${String(productB.heightPx)}`;
  useEffect(() => {
    if (productA === null) return;
    setImageA(productA.widthPx !== null && productA.heightPx !== null ? { width: productA.widthPx, height: productA.heightPx } : null);
    // Only a change of the image or of its size sets the size the zoom refers to.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [aKey, setImageA]);
  useEffect(() => {
    if (productB === null) return;
    setImageB(productB.widthPx !== null && productB.heightPx !== null ? { width: productB.widthPx, height: productB.heightPx } : null);
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [bKey, setImageB]);

  const both = productA !== null && productB !== null;
  const same = both && sameDimensions([{ width: productA.widthPx, height: productA.heightPx }, { width: productB.widthPx, height: productB.heightPx }]);
  const mode: CompareMode = same ? state.mode : 'side';
  const linked = same && state.sync;
  const views = linked ? [viewA, viewA] : [viewA, viewB];

  const update = (next: Partial<typeof state>, replace = false) => {
    setParams(new URLSearchParams(comparisonSearch(params, { ...state, ...next })), replace ? { replace: true } : undefined);
  };
  const [opacity, setOpacity] = useOpacity(state.opacity, (percent) => {
    update({ opacity: percent }, true);
  });
  const back = galleryParams(params).toString();
  const galleryTo = back === '' ? GALLERY_PATH : `${GALLERY_PATH}?${back}`;

  const images: ComparedImage[] = [];
  if (productA !== null && productB !== null) {
    for (const [label, side] of [['A', sideA], ['B', sideB]] as const) {
      if (side.status !== 'ready') continue;
      const { product } = side;
      images.push({
        id: product.id,
        label,
        alt: describe(label, product, t, formatDateTime(new Date(product.time), 'utc')),
        width: product.widthPx,
        height: product.heightPx,
        gaps: gapsOf(side),
      });
    }
  }

  const pickerBase: PickerBase = useMemo(() => {
    const other = choosing === 'a' ? productB : productA;
    return { id: other?.id ?? '', satellite: other?.satellite ?? null, channel: other?.channel ?? null, region: other?.region ?? null };
  }, [choosing, productA, productB]);
  const getProducts = services.api.getProducts;
  const pickerApi: PickerApi | null = useMemo(() => (getProducts === undefined ? null : { getProducts }), [getProducts]);

  const modeLabel: Record<CompareMode, string> = {
    side: t('comparison.mode.side'),
    swipe: t('comparison.mode.swipe'),
    alternate: t('comparison.mode.alternate'),
    fade: t('comparison.mode.fade'),
  };

  return (
    <div className="comparison-layout">
      <PageHeader
        title={t('modules.imageComparison')}
        subtitle={t('comparison.intro')}
        actions={
          <Link className="button button-secondary button-small" to={galleryTo}>
            <Icon icon={ArrowLeft} />
            {t('comparison.backToGallery')}
          </Link>
        }
      />
      <div className="comparison-identity">
        <Identity label="A" side={sideA} context={params} />
        <Identity label="B" side={sideB} context={params} />
      </div>
      {!both && sideA.status !== 'loading' && sideB.status !== 'loading' && (
        <Card>
          <CardBody>
            <EmptyState icon={ImageOff} title={t('comparison.cannotTitle')}>
              {t('comparison.cannotText')}
            </EmptyState>
            <div className="comparison-actions">
              {pickerApi !== null && (
                <Button
                  onClick={() => {
                    setChoosing(sideB.status === 'ready' ? 'a' : 'b');
                  }}
                >
                  {t('comparison.choose', { label: sideB.status === 'ready' ? 'A' : 'B' })}
                </Button>
              )}
              <Link className="button button-secondary" to={galleryTo}>
                {t('comparison.backToGallery')}
              </Link>
            </div>
          </CardBody>
        </Card>
      )}
      {both && (
        <Card>
          <CardBody>
            <div className="comparison-actions">
              <div className="comparison-modes" role="radiogroup" aria-label={t('comparison.modeLabel')}>
                {COMPARE_MODES.map((option) => (
                  <label key={option} className="comparison-mode">
                    <input
                      type="radio"
                      name="comparison-mode"
                      value={option}
                      checked={mode === option}
                      disabled={option !== 'side' && !same}
                      aria-describedby={option !== 'side' && !same ? reasonId : undefined}
                      onChange={() => {
                        update({ mode: option });
                      }}
                    />
                    <span>{modeLabel[option]}</span>
                  </label>
                ))}
              </div>
              <Button
                variant="secondary"
                onClick={() => {
                  update({ a: state.b, b: state.a });
                }}
              >
                <Icon icon={ArrowLeftRight} />
                {t('comparison.swap')}
              </Button>
              {pickerApi !== null && (
                <Button
                  variant="secondary"
                  onClick={() => {
                    setChoosing('b');
                  }}
                >
                  {t('comparison.change', { label: 'B' })}
                </Button>
              )}
              {compareServices !== null && (
                <Can permission="images.export">
                  <CompareInAnimation services={compareServices} a={productA} b={productB} />
                </Can>
              )}
              {mode === 'side' && (
                <Switch
                  label={t('comparison.link')}
                  help={same ? t('comparison.linkHelp') : t('comparison.linkUnavailable')}
                  checked={linked}
                  disabled={!same}
                  onChange={(event) => {
                    update({ sync: event.target.checked });
                  }}
                />
              )}
            </div>
            <div className="comparison-notes">
              {!same && (
                <p id={reasonId} role="note">
                  {t('comparison.dimensionReason', {
                    a: sizeText(productA, t, formatNumber),
                    b: sizeText(productB, t, formatNumber),
                  })}
                </p>
              )}
              <p>{t('comparison.alignmentNote')}</p>
              {mode === 'fade' && <p>{t('comparison.fadeNote')}</p>}
            </div>
          </CardBody>
        </Card>
      )}
      {both && images.length === 2 && (
        <Card>
          <CardBody>
            <ImageComparator
              key={`${productA.id}-${productB.id}`}
              images={images}
              mode={mode}
              views={views}
              linked={linked}
              split={split}
              onSplit={setSplit}
              showing={showing}
              onShowing={setShowing}
              opacity={opacity}
              onOpacity={setOpacity}
              fetcher={services.fetcher}
              retryDelayMs={services.retryDelayMs}
            />
          </CardBody>
        </Card>
      )}
      {pickerApi !== null && choosing !== null && (
        <ImagePicker
          open
          api={pickerApi}
          base={pickerBase}
          onChoose={(product) => {
            update(choosing === 'a' ? { a: product.id } : { b: product.id });
            setChoosing(null);
          }}
          onCancel={() => {
            setChoosing(null);
          }}
        />
      )}
    </div>
  );
}

function sizeText(product: ProductDetail, t: ReturnType<typeof useI18n>['t'], formatNumber: (value: number) => string): string {
  return product.widthPx !== null && product.heightPx !== null
    ? t('comparison.size', { width: formatNumber(product.widthPx), height: formatNumber(product.heightPx) })
    : t('comparison.sizeUnknown');
}
