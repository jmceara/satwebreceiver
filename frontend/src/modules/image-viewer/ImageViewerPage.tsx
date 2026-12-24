// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowLeft, Columns2, Download, Film, ImageOff, Palette, Sparkles } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import { DeleteImageButton, type DeleteProductApi } from './DeleteImageButton';
import { getEnhancements, getImageOperations, getLegend, saveEnhancement } from '../../api/enhancement';
import { deleteDerivedVersion, deleteProduct, getProcessingHistory, getProcessingOf, reapplyProcessing } from '../../api/processing';
import { ProcessingHistory, type ProcessingHistoryApi } from '../image-enhancement/ProcessingHistory';
import { isProductsChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import { getOverlay, type OverlayApi } from '../../api/overlay';
import { imageUrl, previewUrl } from '../../api/products';
import { isApiClientError } from '../../api/errors';
import type { ApiClient } from '../../api/client';
import { PRODUCTS_CHANNEL, type InheritedSources, type ProductCalibration, type ProductCoverage, type ProductDetail, type ProductNavigation } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { ColourLegend } from '../../components/ColourLegend';
import { CardBody } from '../../components/CardBody';
import { completenessText, reasonKeys } from '../../components/completeness';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { ExportMenu } from '../../components/ExportMenu';
import { Icon } from '../../components/Icon';
import { ImageViewer, type LoadedImage } from '../../components/ImageViewer';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { MissingAreasLegend, MissingAreasOverlay } from '../../components/MissingAreas';
import { useViewTransform, type ViewController } from '../../components/useViewTransform';
import { ZoomControls } from '../../components/ZoomControls';
import { useI18n } from '../../i18n/useI18n';
import { ImageMeaning, meaningOf } from '../../shared/imageMeaning';
import { AdvancedOnly } from '../../shared/interfaceMode';
import { PageHeader } from '../../layout/PageHeader';
import { DerivedNotice, viewerLinkTo } from './DerivedNotice';
import { EditFromSources, type ProcessingOfApi } from './EditFromSources';
import { ListingNavigation, type NavigationFocus, type NeighborsState } from './ListingNavigation';
import { ANIMATION_PATH, animationSearch } from '../image-animation/series';
import { comparisonLink } from '../image-comparison/comparison';
import { ImagePicker } from '../image-comparison/ImagePicker';
import { enhancementLink } from '../image-enhancement/address';
import { galleryParams } from '../image-gallery/galleryView';
import { listingParams, viewerSearch } from './listing';
import { localized } from '../product-catalog/catalogSearch';
import { type ChannelLookup, useChannelLookup } from '../product-catalog/useCatalog';
import { MapLayersCard } from './MapLayersCard';
import { MapLinesCanvas } from './MapLinesCanvas';
import { prepareLayers } from './mapDraw';
import { GRID_STEP_PARAM, LAYERS_PARAM, readSelection, shownLayers, writeSelection, type MapSelection } from './mapLayers';
import { MetadataPanel, type MetadataApi } from './MetadataPanel';
import { PixelReadout, type PixelApi } from './PixelReadout';
import { createPointerStore } from './pointerStore';
import { useMapOverlay } from './useMapOverlay';
import { useDownloadWithLegend, type SaveApi } from './useDownloadWithLegend';
import { useVersionChannels, type VersionListApi } from './useVersionChannels';
import { useVersionLegend, type LegendApi } from './useVersionLegend';
import { ProductInfoPanel } from './ProductInfoPanel';

/** Where the gallery is. */
export const GALLERY_PATH = '/image-gallery';

/** What the viewer needs from the application. */
export interface ViewerServices {
  readonly api: Pick<ApiClient, 'getProduct' | 'getProductNeighbors' | 'getTilesManifest'> &
    Partial<Pick<ApiClient, 'getCatalog' | 'getProductMetadata' | 'getProductHistory' | 'getProductCoverage' | 'getProductExports' | 'getProducts' | 'getProductPixel'>> & {
      /** The derived versions of a product: tells whether a version is a colour image (task 251). */
      readonly getEnhancements?: VersionListApi | undefined;
      /** The legend and the caption facts of a colour version (task 248); without it the viewer shows no legend. */
      readonly getLegend?: LegendApi | undefined;
      /** Stores a chain as a derived version: the "Download with legend" action (task 248). */
      readonly saveEnhancement?: SaveApi | undefined;
      /** The map lines of an image in its own pixels (task 246); without it the viewer offers no map layers. */
      readonly getOverlay?: OverlayApi | undefined;
      /** The processing history of an original, the re-application of a chain and the deletion of a derived version (task 106); without them the viewer shows no history. */
      readonly getProcessingHistory?: ProcessingHistoryApi['getProcessingHistory'] | undefined;
      readonly reapplyProcessing?: ProcessingHistoryApi['reapplyProcessing'] | undefined;
      readonly deleteDerivedVersion?: ProcessingHistoryApi['deleteDerivedVersion'] | undefined;
      readonly getImageOperations?: ProcessingHistoryApi['getImageOperations'] | undefined;
      /** The record of one derived version (task 273): the "Edit" action of a version; without it the viewer offers none. */
      readonly getProcessingOf?: ProcessingOfApi | undefined;
      /** Deletes the image with its versions (task 294); without it the viewer offers no deletion. */
      readonly deleteProduct?: DeleteProductApi | undefined;
    };
  /** The channel of the index changes: an image in reception is refreshed when its notice arrives (task 094). */
  readonly socket?: Pick<SocketClient, 'subscribe'> | undefined;
  /** Starts a download from an address (tests replace it: a browser follows a link). */
  readonly startDownload?: ((url: string) => void) | undefined;
  /** Replaces `fetch` for the image (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again (tests). */
  readonly retryDelayMs?: number | undefined;
}

const APPLICATION_SERVICES: ViewerServices = { api: {
    ...api,
    getEnhancements: (id, options) => getEnhancements(api, id, options),
    getLegend: (id, chain, maxTicks, options) => getLegend(api, id, chain, maxTicks, options),
    saveEnhancement: (id, chain) => saveEnhancement(api, id, chain),
    getOverlay: (id, layers, step, options) => getOverlay(api, id, layers, step, options),
    getProcessingHistory: (id, options) => getProcessingHistory(api, id, options),
    getProcessingOf: (id, version, options) => getProcessingOf(api, id, version, options),
    reapplyProcessing: (id, version) => reapplyProcessing(api, id, version),
    deleteDerivedVersion: (id, version) => deleteDerivedVersion(api, id, version),
    getImageOperations: (options) => getImageOperations(api, options),
    deleteProduct: (id) => deleteProduct(api, id),
  },
  socket,
};

/** The least time between two refreshes of an image in reception, in milliseconds: a secondary update that never runs faster. */
export const LIVE_REFRESH_MS = 2_000;
/** The size the viewer asks the partial rendition at: one of the sizes the server offers. */
const PARTIAL_SIDE = 2048;

/** What the readout under the pointer is made of, from the metadata of an image (tasks 244, 245 and 292). */
interface ReadoutSources {
  readonly calibration: ProductCalibration | null;
  readonly navigation: ProductNavigation | null;
  /** A derived image: the sources of its navigation and of its values (task 292). */
  readonly inherited: InheritedSources | null;
}

const NO_READOUT: ReadoutSources = { calibration: null, navigation: null, inherited: null };
const IDENTIFIER = /^[0-9a-f]{32}$/;

/** The gallery address that keeps the page, its size, the filters and the organization the viewer was reached from. */
export function galleryLink(params: URLSearchParams): string {
  const search = galleryParams(params).toString();
  return search === '' ? GALLERY_PATH : `${GALLERY_PATH}?${search}`;
}

function NotFound({ back }: { readonly back: string }) {
  const { t } = useI18n();
  return (
    <Card>
      <CardBody>
        <EmptyState
          icon={ImageOff}
          title={t('viewer.notFoundTitle')}
          action={
            <Link className="button button-secondary" to={back}>
              {t('viewer.notFoundAction')}
            </Link>
          }
        >
          {t('viewer.notFoundText')}
        </EmptyState>
      </CardBody>
    </Card>
  );
}

/** The text alternative of the image: what the product is, from the product information only. */
function describe(product: ProductDetail, t: ReturnType<typeof useI18n>['t'], when: string): string {
  const parts = [
    product.satellite,
    product.channel === null ? (product.title ?? null) : t('gallery.channel', { channel: product.channel }),
    product.region,
    when,
    t(`gallery.status.${product.status}`),
  ].filter((part): part is string => part !== null);
  return parts.join(', ');
}

/** Where the product stands in its listing; the answer of another product is never taken for this one's. */
function useNeighbors(services: ViewerServices, id: string | null, listing: string): NeighborsState {
  const load = useCallback(
    (signal: AbortSignal) =>
      id === null
        ? Promise.reject(new Error('no product'))
        : services.api.getProductNeighbors(id, new URLSearchParams(listing), { signal }),
    [services.api, id, listing],
  );
  const request = useRequest(load);
  if (id === null) return { status: 'none' };
  if (request.status === 'success') return { status: 'ready', neighbors: request.data };
  if (request.status === 'error') {
    return isApiClientError(request.error) && request.error.code === 'image.not_in_listing'
      ? { status: 'none' }
      : { status: 'error' };
  }
  return { status: 'loading' };
}

interface ProductProps {
  readonly id: string;
  readonly back: string;
  readonly services: ViewerServices;
  readonly view: ViewController;
  readonly neighbors: NeighborsState;
  readonly go: (which: 'previous' | 'next') => void;
  readonly focus: NavigationFocus;
  readonly onFocused: () => void;
  /** The description of a channel from the product catalog, when it has one. */
  readonly channelOf: ChannelLookup;
}

function Product({ id, back, services, view, neighbors, go, focus, onFocused, channelOf }: ProductProps) {
  const { t, formatDateTime, formatNumber, language } = useI18n();
  const [context, setContext] = useSearchParams();
  const navigate = useNavigate();
  const [picking, setPicking] = useState(false);
  const getProducts = services.api.getProducts;
  const pickerApi = useMemo(() => (getProducts === undefined ? null : { getProducts }), [getProducts]);
  const { getProcessingHistory: readHistory, reapplyProcessing: reapplyChain, deleteDerivedVersion: removeVersion, getImageOperations: readOperations } = services.api;
  const historyApi = useMemo<ProcessingHistoryApi | null>(
    () =>
      readHistory === undefined || reapplyChain === undefined || removeVersion === undefined
        ? null
        : { getProcessingHistory: readHistory, reapplyProcessing: reapplyChain, deleteDerivedVersion: removeVersion, getImageOperations: readOperations },
    [readHistory, reapplyChain, removeVersion, readOperations],
  );
  const load = useCallback((signal: AbortSignal) => services.api.getProduct(id, { signal }), [services.api, id]);
  const request = useRequest(load);
  const [shown, setShown] = useState<{ readonly id: string; readonly image: LoadedImage } | null>(null);
  const { getProductMetadata, getProductHistory } = services.api;
  // The panel is offered only when the services can answer it; the object is stable so its requests are not repeated.
  const metadataApi = useMemo<MetadataApi | null>(
    () => (getProductMetadata === undefined || getProductHistory === undefined ? null : { getProductMetadata, getProductHistory }),
    [getProductMetadata, getProductHistory],
  );
  const { setImage } = view;
  const getExports = services.api.getProductExports;
  const exportApi = useMemo(() => (getExports === undefined ? null : { getProductExports: getExports }), [getExports]);
  const loadedProduct = request.data;
  const [revision, setRevision] = useState(0);
  const [pattern, setPattern] = useState(true);
  // What was received, for an image that is not complete: the missing areas, the counts and the reasons.
  const getCoverage = services.api.getProductCoverage;
  // An enhanced version (task 096) has no coverage of its own: the lines of the original were cropped or turned.
  const derivedFrom = loadedProduct?.derivedFrom;
  const wantsCoverage =
    getCoverage !== undefined &&
    derivedFrom === undefined &&
    (loadedProduct?.status === 'incomplete' || loadedProduct?.status === 'in_progress');
  const loadCoverage = useCallback(
    (signal: AbortSignal): Promise<ProductCoverage | null> =>
      wantsCoverage ? getCoverage(id, { signal }) : Promise.resolve(null),
    [wantsCoverage, getCoverage, id],
  );
  const coverageRequest = useRequest(loadCoverage);
  const coverage = wantsCoverage ? coverageRequest.data : null;
  // The physical value of the counts (task 244) and the navigation (task 245): read from the metadata once the
  // product is known to be an image; the readout under the pointer is offered only where the product has a
  // calibration, a navigation or colour.
  const getMetadata = services.api.getProductMetadata;
  const getPixel = services.api.getProductPixel;
  const pixelApi = useMemo<PixelApi | null>(() => (getPixel === undefined ? null : { getProductPixel: getPixel }), [getPixel]);
  const wantsReadout = getMetadata !== undefined && pixelApi !== null && loadedProduct?.media === 'image';
  const loadReadout = useCallback(
    (signal: AbortSignal): Promise<ReadoutSources> =>
      wantsReadout
        ? getMetadata(id, { signal }).then((metadata) => ({
            calibration: metadata.calibration ?? null,
            navigation: metadata.navigation ?? null,
            inherited: metadata.inherited ?? null,
          }))
        : Promise.resolve(NO_READOUT),
    [wantsReadout, getMetadata, id],
  );
  const readoutRequest = useRequest(loadReadout);
  const sources = (wantsReadout ? readoutRequest.data : null) ?? NO_READOUT;
  const { calibration, navigation, inherited } = sources;
  // A colour version (task 251) has no calibration: its pixel is read as a colour, and nothing can be enhanced from it.
  const version = useVersionChannels(services.api.getEnhancements, loadedProduct ?? undefined);
  const colour = version.channels > 1;
  // The legend of the colours (task 248): an overlay the viewer can hide, never part of the image; and its download.
  const legend = useVersionLegend(services.api.getLegend, derivedFrom, version.chain, colour);
  const [legendOn, setLegendOn] = useState(true);
  const withLegend = useDownloadWithLegend(services.api.saveEnhancement, derivedFrom, version.chain, language, services.startDownload);
  // A derived version reads the location and the value of its sources (task 292).
  const inherits = inherited !== null && (inherited.navigationFrom !== undefined || inherited.valuesFrom !== undefined);
  const readable = (calibration !== null || navigation !== null || colour || inherits) && pixelApi !== null;
  const [pointer] = useState(createPointerStore);
  // The map layers (task 246): the selection is in the address; the lines are asked of the server only once a layer is on.
  const layersParam = context.get(LAYERS_PARAM);
  const stepParam = context.get(GRID_STEP_PARAM);
  const selection = useMemo(() => readSelection(layersParam, stepParam), [layersParam, stepParam]);
  const changeSelection = useCallback(
    (next: MapSelection) => {
      setContext((current) => writeSelection(current, next));
    },
    [setContext],
  );
  const getMapOverlay = services.api.getOverlay;
  const wantsMap = getMapOverlay !== undefined && loadedProduct?.media === 'image';
  // A derived version is drawn with the navigation it inherits (task 292); its metadata says beforehand when there is none.
  const mapKnownReason = derivedFrom !== undefined && inherited !== null && inherited.navigationFrom === undefined ? (inherited.navigationReason ?? null) : null;
  const map = useMapOverlay(getMapOverlay, id, selection, wantsMap && mapKnownReason === null);
  const mapAnswer = map.state.status === 'ready' ? map.state.overlay : map.state.status === 'loading' ? map.state.previous : null;
  const imageWidth = view.image?.width ?? null;
  const imageHeight = view.image?.height ?? null;
  const mapPrepared = useMemo(
    () =>
      mapAnswer === null || !mapAnswer.georeferenced || imageWidth === null || imageHeight === null
        ? []
        : prepareLayers(mapAnswer.layers, mapAnswer, { width: imageWidth, height: imageHeight }),
    [mapAnswer, imageWidth, imageHeight],
  );
  const mapDrawn = useMemo(() => {
    const shown = shownLayers(mapAnswer, selection).map((layer) => layer.id);
    return mapPrepared.filter((layer) => shown.includes(layer.id));
  }, [mapAnswer, mapPrepared, selection]);
  const { reload: reloadProduct } = request;
  const { reload: reloadCoverage } = coverageRequest;
  const liveSocket = services.socket;
  // An image in reception: on a notice of the index about this product, the product, its coverage and
  // the picture are loaded again, at most once per LIVE_REFRESH_MS; the zoom and position are kept.
  useEffect(() => {
    if (liveSocket === undefined) return undefined;
    let last = 0;
    let timer: number | undefined;
    const refresh = () => {
      last = Date.now();
      timer = undefined;
      reloadProduct();
      reloadCoverage();
      setRevision((value) => value + 1);
    };
    const unsubscribe = liveSocket.subscribe(PRODUCTS_CHANNEL, isProductsChanged, {
      onEvent: (event) => {
        if (event.data.id !== id || timer !== undefined) return;
        const wait = LIVE_REFRESH_MS - (Date.now() - last);
        if (wait <= 0) refresh();
        else timer = window.setTimeout(refresh, wait);
      },
    });
    return () => {
      unsubscribe();
      if (timer !== undefined) window.clearTimeout(timer);
    };
  }, [liveSocket, id, reloadProduct, reloadCoverage]);
  // The size the zoom refers to is the original's, as the index holds it. Only a change of the product or of
  // its size sets it again: a refresh of an image in reception keeps the zoom and the position (task 094).
  const loadedId = loadedProduct?.id ?? null;
  const loadedWidth = loadedProduct?.widthPx ?? null;
  const loadedHeight = loadedProduct?.heightPx ?? null;
  useEffect(() => {
    if (loadedId === null) return;
    setImage(loadedWidth !== null && loadedHeight !== null ? { width: loadedWidth, height: loadedHeight } : null);
  }, [loadedId, loadedWidth, loadedHeight, setImage]);

  if (request.data === null) {
    if (request.status === 'error') {
      const missing =
        isApiClientError(request.error) &&
        (request.error.status === 404 || request.error.code === 'image.invalid_identifier');
      return missing ? <NotFound back={back} /> : <ErrorBlock error={request.error} onRetry={request.reload} />;
    }
    return <LoadingIndicator />;
  }
  const product = request.data;
  const when = formatDateTime(new Date(product.time), 'utc');
  const loaded = shown !== null && shown.id === product.id ? shown.image : null;
  const awaitingCoverage = wantsCoverage && coverageRequest.status === 'loading' && coverageRequest.data === null;
  const gaps =
    coverage !== null && coverage.known && coverage.widthPx !== null && coverage.heightPx !== null
      ? coverage.missingRegions
      : [];
  // The server sends a rendition with the areas not received transparent when whole lines are missing.
  const partial = coverage !== null && coverage.known && gaps.some((region) => region.x === 0 && region.width === coverage.widthPx);
  const received = completenessText(t, formatNumber, product.status, product.completeness);
  const described = channelOf(product.satellite, product.channel);
  return (
    <div className="viewer-layout">
      <div className="viewer-main">
        <Card>
          <CardBody>
            {product.media === 'image' && awaitingCoverage ? (
              <LoadingIndicator />
            ) : product.media === 'image' ? (
              <ImageViewer
                src={partial ? imageUrl(product.id, PARTIAL_SIDE) : previewUrl(product.id)}
                preview={!partial}
                fallbackSrc={partial ? previewUrl(product.id) : imageUrl(product.id)}
                revision={revision}
                overlay={
                  coverage !== null && gaps.length > 0 && coverage.widthPx !== null && coverage.heightPx !== null ? (
                    <MissingAreasOverlay
                      regions={gaps}
                      width={coverage.widthPx}
                      height={coverage.heightPx}
                      scale={view.view.scale}
                      pattern={pattern}
                    />
                  ) : undefined
                }
                alt={describe(product, t, when)}
                stageOverlay={
                  <>
                    {mapDrawn.length > 0 && view.image !== null && (
                      <MapLinesCanvas layers={mapDrawn} view={view.view} area={view.area} image={view.image} />
                    )}
                    {legend !== null && legendOn && <ColourLegend legend={legend.legend} facts={legend.facts} placement="overlay" />}
                  </>
                }
                onPointer={readable && !awaitingCoverage ? pointer.set : undefined}
                fetcher={services.fetcher}
                retryDelayMs={services.retryDelayMs}
                view={view}
                tiles={{ id: product.id, api: services.api }}
                navigation={{
                  previous: neighbors.status === 'ready' && neighbors.neighbors.previous !== null ? () => { go('previous'); } : null,
                  next: neighbors.status === 'ready' && neighbors.neighbors.next !== null ? () => { go('next'); } : null,
                }}
                toolbar={
                  <>
                    <ZoomControls view={view} />
                    <ListingNavigation
                      state={neighbors}
                      focus={focus}
                      onFocused={onFocused}
                      onPrevious={() => {
                        go('previous');
                      }}
                      onNext={() => {
                        go('next');
                      }}
                    />
                    {pickerApi !== null && (
                      <Button
                        variant="secondary"
                        size="small"
                        onClick={() => {
                          setPicking(true);
                        }}
                      >
                        <Icon icon={Columns2} />
                        {t('comparison.compareWith')}
                      </Button>
                    )}
                    {legend !== null && (
                      <Button
                        variant="secondary"
                        size="small"
                        aria-pressed={legendOn}
                        title={t('viewer.legend.toggleHelp')}
                        onClick={() => {
                          setLegendOn((on) => !on);
                        }}
                      >
                        <Icon icon={Palette} />
                        {t('viewer.legend.toggle')}
                      </Button>
                    )}
                    {legend !== null && withLegend.run !== null && (
                      <Button
                        variant="secondary"
                        size="small"
                        disabled={withLegend.state === 'busy'}
                        title={t('viewer.legend.downloadHelp')}
                        onClick={withLegend.run}
                      >
                        <Icon icon={Download} />
                        {withLegend.state === 'busy' ? t('viewer.legend.preparing') : t('viewer.legend.download')}
                      </Button>
                    )}
                    {colour ? (
                      <Button variant="secondary" size="small" disabled title={t('viewer.derived.enhanceUnavailable')}>
                        <Icon icon={Sparkles} />
                        {t('imageEnhancement.enhance')}
                      </Button>
                    ) : (
                      !version.pending && (
                        <Link className="button button-secondary button-small" to={enhancementLink(context, product.id)}>
                          <Icon icon={Sparkles} />
                          {t('imageEnhancement.enhance')}
                        </Link>
                      )
                    )}
                    {product.satellite !== null && (
                      <Link
                        className="icon-button"
                        to={{ pathname: ANIMATION_PATH, search: animationSearch(product) }}
                        aria-label={t('imageAnimation.animateThis')}
                        title={t('imageAnimation.animateThis')}
                      >
                        <Icon icon={Film} />
                      </Link>
                    )}
                  </>
                }
                onLoaded={(image) => {
                  setShown({ id: product.id, image });
                  // No size in the index: the full content, once it is shown, is the original's size.
                  if (product.widthPx === null && image.variant !== 'preview' && view.image === null) {
                    setImage({ width: image.width, height: image.height });
                  }
                }}
              />
            ) : (
              <EmptyState icon={ImageOff} title={t('viewer.notAnImageTitle')}>
                {t('viewer.notAnImageText')}
              </EmptyState>
            )}
            {derivedFrom !== undefined && !version.pending && (
              <ImageMeaning
                meaning={meaningOf({ rule: product.rule, chain: version.chain, recipe: version.recipe })}
                channel={
                  described === null
                    ? null
                    : { name: t('gallery.channel', { channel: product.channel ?? '' }), shows: localized(described.shows, language), uses: localized(described.uses, language) }
                }
              />
            )}
          </CardBody>
        </Card>
        {withLegend.state === 'failed' && (
          <Alert tone="error">{t('viewer.legend.failed')}</Alert>
        )}
        {wantsMap && (
          <AdvancedOnly panel="mapLayers">
            <MapLayersCard selection={selection} onChange={changeSelection} state={map.state} knownReason={mapKnownReason} onRetry={map.retry} />
          </AdvancedOnly>
        )}
        {readable && (
          <PixelReadout
            id={product.id}
            api={pixelApi}
            calibration={colour ? null : calibration}
            colour={colour}
            inherited={inherited}
            pointer={pointer}
          />
        )}
        {coverage !== null && gaps.length > 0 && (
          <MissingAreasLegend
            regions={gaps}
            complete={coverage.regionsComplete}
            pattern={pattern}
            onTogglePattern={() => {
              setPattern((value) => !value);
            }}
          />
        )}
        {product.derivedFrom !== undefined && (
          <DerivedNotice
            product={product}
            original={product.derivedFrom}
            getProduct={services.api.getProduct}
            context={context}
            colour={colour}
            parents={product.derivedFromAll}
            action={
              services.api.getProcessingOf === undefined ? undefined : (
                <EditFromSources product={product} getProcessingOf={services.api.getProcessingOf} context={context} />
              )
            }
          />
        )}
        {historyApi !== null && product.media === 'image' && (
          <AdvancedOnly panel="processingHistory">
            <ProcessingHistory
              productId={product.derivedFrom ?? product.id}
              only={product.derivedFrom === undefined ? undefined : product.id}
              api={historyApi}
              pickerApi={pickerApi ?? undefined}
              base={{ id: product.id, satellite: product.satellite, channel: product.channel, region: product.region }}
              viewerTo={(target) => viewerLinkTo(context, target)}
              onDeleted={(deleted) => {
                if (deleted === product.id && product.derivedFrom !== undefined) {
                  void navigate(viewerLinkTo(context, product.derivedFrom));
                }
              }}
            />
          </AdvancedOnly>
        )}
        {product.status === 'incomplete' && product.derivedFrom === undefined && (
          <Alert tone="attention" title={t('viewer.incompleteTitle')}>
            <p>{coverage !== null && coverage.known ? t('viewer.incompleteText') : t('viewer.incompleteUnknownText')}</p>
            {received !== null && <p>{received}</p>}
            {coverage !== null && coverage.known && (
              <>
                <p className="viewer-why-title">{t('viewer.why.title')}</p>
                <ul className="viewer-why">
                  {(reasonKeys(coverage).length > 0 ? reasonKeys(coverage) : (['viewer.why.unknown'] as const)).map((key) => (
                    <li key={key}>{t(key)}</li>
                  ))}
                </ul>
              </>
            )}
          </Alert>
        )}
        {product.status === 'in_progress' && product.derivedFrom === undefined && (
          <Alert tone="info" title={t('viewer.inProgressTitle')}>
            <p>{t('viewer.inProgressText')}</p>
            {received !== null && <p>{received}</p>}
            {services.socket !== undefined && (
              <p className="viewer-live">
                {t('viewer.missing.live')}
              </p>
            )}
          </Alert>
        )}
      </div>
      <aside className="viewer-side" aria-label={t('viewer.info.title')}>
        {exportApi !== null && <ExportMenu key={`${product.id}-${product.status}`} id={product.id} api={exportApi} />}
        <ProductInfoPanel product={product} shown={loaded} channel={described} />
        {metadataApi !== null && <MetadataPanel id={product.id} api={metadataApi} />}
      </aside>
      {pickerApi !== null && picking && (
        <ImagePicker
          open
          api={pickerApi}
          base={product}
          onChoose={(other) => {
            setPicking(false);
            void navigate(comparisonLink(context, product.id, other.id));
          }}
          onCancel={() => {
            setPicking(false);
          }}
        />
      )}
    </div>
  );
}

/**
 * The Image Viewer: one stored image, fitted to the window or in full screen, with its product
 * information. It is reached from the gallery (`/image-viewer?product=<id>&page=<n>&size=<n>`; the
 * last two only bring the person back to the page they came from) and has no menu item. An unknown
 * or removed product says so and links to the gallery; an incomplete or in-progress one is shown with
 * its status, the counts of what was received and the areas that were not received marked over the picture
 * (task 094); an image in reception is refreshed while it is received.
 */
export function ImageViewerPage({ services = APPLICATION_SERVICES }: { readonly services?: ViewerServices }) {
  const { t } = useI18n();
  const [params] = useSearchParams();
  const navigate = useNavigate();
  const id = params.get('product');
  const back = galleryLink(params);
  const valid = id !== null && IDENTIFIER.test(id);
  const view = useViewTransform();
  const listing = useMemo(() => listingParams(params).toString(), [params]);
  const neighbors = useNeighbors(services, valid ? id : null, listing);
  const channelOf = useChannelLookup(services.api);
  // The button used to move, and the product it was used on: the focus goes to it in the next product's viewer.
  const [focus, setFocus] = useState<{ readonly which: 'previous' | 'next'; readonly from: string } | null>(null);
  const onFocused = useCallback(() => {
    setFocus(null);
  }, []);
  const go = (which: 'previous' | 'next') => {
    if (id === null || neighbors.status !== 'ready') return;
    const target = which === 'previous' ? neighbors.neighbors.previous : neighbors.neighbors.next;
    if (target === null) return;
    setFocus({ which, from: id });
    void navigate({ search: viewerSearch(params, target, neighbors.neighbors.position + (which === 'previous' ? -1 : 1)) });
  };
  const header = (
    <PageHeader
      title={t('modules.imageViewer')}
      subtitle={t('viewer.intro')}
      actions={
        <>
          {valid && services.api.deleteProduct !== undefined && (
            <DeleteImageButton
              id={id}
              remove={services.api.deleteProduct}
              onDeleted={() => {
                void navigate(back);
              }}
            />
          )}
          <Link className="button button-secondary button-small" to={back}>
            <Icon icon={ArrowLeft} />
            {t('viewer.back')}
          </Link>
        </>
      }
    />
  );
  return (
    <>
      {header}
      {valid ? (
        <Product key={id} id={id} back={back} services={services} view={view} neighbors={neighbors} go={go} focus={focus !== null && focus.from !== id ? focus.which : null} onFocused={onFocused} channelOf={channelOf} />
      ) : (
        <NotFound back={back} />
      )}
    </>
  );
}
