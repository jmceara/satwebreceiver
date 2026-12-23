// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowLeft, Blend, ExternalLink, ImageOff, Layers, Save, SlidersHorizontal } from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { Link, useSearchParams, type To } from 'react-router';

import { api } from '../../api';
import type { ApiClient } from '../../api/client';
import {
  getComposites,
  resolveComposite,
  saveComposite,
  type CompositeExample,
  type CompositeServices,
  type CompositeSources,
} from '../../api/composite';
import {
  deleteRecipe,
  fetchCompositions,
  fetchScanSiblings,
  putRecipe,
  resolveComposition,
  saveComposition,
  type CompositionServices,
  type Recipe,
  type Sources,
} from '../../api/composition';
import {
  getEnhancements,
  getHistogram,
  getImageOperations,
  saveEnhancement,
  type ChainStep,
  type EnhancementList,
  type Histogram,
  type OperationList,
  type SavedEnhancement,
} from '../../api/enhancement';
import { isApiClientError } from '../../api/errors';
import {
  deleteImageTable,
  fetchImageTables,
  importImageTable,
  type ImageTables,
  type ImportedTables,
  type TableImport,
} from '../../api/imageTables';
import { deleteTable2d, fetchTables2d, importTable2d } from '../../api/imageTables2d';
import { versionDownloadUrl } from '../../api/products';
import type { ProductDetail } from '../../api/types';
import { deleteDerivedVersion, getProcessingHistory, getProcessingOf, reapplyProcessing, type ProcessingEntry } from '../../api/processing';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { Can, useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { StateBadge } from '../../components/StateBadge';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { formatBytes } from '../../components/bytes';
import { ENHANCED_TYPE } from '../../components/productType';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { VIEWER_PATH } from '../image-gallery/ImageGalleryPage';
import { viewerLinkTo } from '../image-viewer/DerivedNotice';
import { galleryParams } from '../image-gallery/galleryView';
import { GALLERY_PATH } from '../image-viewer/ImageViewerPage';
import { IDENTIFIER } from './address';
import {
  NO_PROBLEMS,
  chainBody,
  sortProblems,
  stepProblems,
  stepsFromChain,
  type EditorStep,
} from './chain';
import { ChainEditor } from './ChainEditor';
import { CompositePanel } from './CompositePanel';
import { EMPTY_COMPOSITE_DRAFT, type CompositeDraft } from './composite';
import { CompositionPanel } from './CompositionPanel';
import { EMPTY_DRAFT, draftFromRecipe, stepCount, type Draft, type Origin } from './composition';
import { HistogramPanel } from './HistogramPanel';
import { PreviewPanel, type View } from './PreviewPanel';
import { TablesPanel } from './TablesPanel';
import type { Table2dServices } from './Tables2dSection';
import { ProcessingHistory, type ProcessingHistoryApi } from './ProcessingHistory';
import { ChainSummary, SavedVersions } from './SavedVersions';
import { usePreview } from './usePreview';
import { useNames } from './useNames';
import { EDIT_PARAM, compositeExampleOf, editPlanOf, type EditPlan } from './recipeEdit';

/** What the screen needs from the application. */
export interface EnhancementServices {
  readonly api: {
    readonly getProduct: ApiClient['getProduct'];
    readonly getImageOperations: (options?: { readonly signal?: AbortSignal }) => Promise<OperationList>;
    readonly getEnhancements: (id: string, options?: { readonly signal?: AbortSignal }) => Promise<EnhancementList>;
    readonly saveEnhancement: (id: string, chain: readonly ChainStep[], options?: { readonly signal?: AbortSignal }) => Promise<SavedEnhancement>;
    readonly getImageTables: (options?: { readonly signal?: AbortSignal }) => Promise<ImageTables>;
    readonly importImageTable: (table: TableImport) => Promise<ImportedTables>;
    readonly deleteImageTable: (id: string) => Promise<null>;
    /** The two-dimensional false colour tables (task 253); without all three the screen shows no section for them. */
    readonly getImageTables2d?: Table2dServices['list'] | undefined;
    readonly importImageTable2d?: Table2dServices['importTable'] | undefined;
    readonly deleteImageTable2d?: Table2dServices['deleteTable'] | undefined;
    /** The histogram of a chain (task 099). Without it the screen shows no histogram: a service that cannot make one does not show one. */
    readonly getHistogram?:
      | ((id: string, chain: readonly ChainStep[], maxSide: number, bins: number, options?: { readonly signal?: AbortSignal }) => Promise<Histogram>)
      | undefined;
    /** The processing history of an original, the re-application of a chain and the deletion of a derived version (task 106); without them the screen shows no history. */
    readonly getProcessingHistory?: ProcessingHistoryApi['getProcessingHistory'] | undefined;
    readonly reapplyProcessing?: ProcessingHistoryApi['reapplyProcessing'] | undefined;
    readonly deleteDerivedVersion?: ProcessingHistoryApi['deleteDerivedVersion'] | undefined;
    /** The list the image a chain is applied to is chosen from; without it the history offers no re-application. */
    readonly getProducts?: ApiClient['getProducts'] | undefined;
    /** The record of one derived version (task 273): what the screen is prefilled from (`?edit=<version>`). */
    readonly getProcessingOf?:
      | ((id: string, version: string, options?: { readonly signal?: AbortSignal }) => Promise<ProcessingEntry>)
      | undefined;
  };
  /**
   * What the RGB composition needs (task 104). Without it the screen offers the operation chain only: a service that
   * cannot compose does not show a mode that would not work.
   */
  readonly composition?: CompositionServices | undefined;
  /**
   * What the blended and layered composites need (task 247). Without it the screen does not offer them: a service that
   * cannot combine does not show a mode that would not work.
   */
  readonly composite?: CompositeServices | undefined;
  /** Replaces `fetch` for the preview and the original picture (tests). */
  readonly fetcher?: typeof fetch | undefined;
  /** Replaces the wait after the last change before a preview is asked for (tests). */
  readonly debounceMs?: number | undefined;
  /** Replaces the wait after a busy answer (tests). */
  readonly busyDelayMs?: number | undefined;
  /** Replaces the wait before a rendition that is not ready is asked for again (tests). */
  readonly retryDelayMs?: number | undefined;
}

const APPLICATION_SERVICES: EnhancementServices = {
  api: {
    getProduct: (id, options) => api.getProduct(id, options),
    getImageOperations: (options) => getImageOperations(api, options),
    getEnhancements: (id, options) => getEnhancements(api, id, options),
    saveEnhancement: (id, chain, options) => saveEnhancement(api, id, chain, options),
    getImageTables: (options) => fetchImageTables(api, options),
    importImageTable: (table) => importImageTable(api, table),
    deleteImageTable: (id) => deleteImageTable(api, id),
    getImageTables2d: (options) => fetchTables2d(api, options),
    importImageTable2d: (table) => importTable2d(api, table),
    deleteImageTable2d: (id) => deleteTable2d(api, id),
    getHistogram: (id, chain, maxSide, bins, options) => getHistogram(api, id, chain, maxSide, bins, options),
    getProcessingHistory: (id, options) => getProcessingHistory(api, id, options),
    reapplyProcessing: (id, version) => reapplyProcessing(api, id, version),
    deleteDerivedVersion: (id, version) => deleteDerivedVersion(api, id, version),
    getProducts: (query, options) => api.getProducts(query, options),
    getProcessingOf: (id, version, options) => getProcessingOf(api, id, version, options),
  },
  composition: {
    getCompositions: (options) => fetchCompositions(api, options),
    getScanSiblings: (id, options) => fetchScanSiblings(api, id, options),
    resolve: (subject, anchor, options) => resolveComposition(api, subject, anchor, options),
    saveComposition: (recipe, sources, post) => saveComposition(api, recipe, sources, undefined, post),
    putRecipe: (id, recipe, replace) => putRecipe(api, id, recipe, replace),
    deleteRecipe: (id) => deleteRecipe(api, id),
  },
  composite: {
    getComposites: (options) => getComposites(api, options),
    resolve: (subject, anchor, options) => resolveComposite(api, subject, anchor, options),
    saveComposite: (recipe, sources, post) => saveComposite(api, recipe, sources, undefined, post),
  },
};

/** The longest side of the preview and of the original picture beside it: larger on a wide screen. */
function previewSide(): number {
  return typeof window.matchMedia === 'function' && window.matchMedia('(min-width: 1024px)').matches ? 2048 : 1024;
}

interface WorkspaceProps {
  readonly services: EnhancementServices;
  readonly product: ProductDetail;
  readonly operations: OperationList;
}

/**
 * The kind of enhancement being edited: an operation chain on one image, an RGB composition of three (task 104), or a
 * blended, layered or day/night composite of two renditions of a scan (task 247).
 */
type Mode = 'chain' | 'composition' | 'composite';

type SaveState =
  | { readonly status: 'idle' }
  | { readonly status: 'saving' }
  | { readonly status: 'saved'; readonly result: SavedEnhancement }
  | { readonly status: 'error'; readonly error: unknown };

/** What the record of an edited version gave (task 273). */
interface EditLoad {
  /** `null`: the record is not one the editor reads. */
  readonly plan: EditPlan | null;
  /** The built-in composite the recipe of a composite is, when it is one. */
  readonly example: CompositeExample | null;
}

interface EditBannerProps {
  readonly request: RequestResult<EditLoad | null>;
  readonly version: string;
  readonly skipped: number;
  readonly viewerTo: (id: string) => To;
}

/** Says which stored version the editor was filled from, or why it could not be (task 273). */
function EditBanner({ request, version, skipped, viewerTo }: EditBannerProps) {
  const { t } = useI18n();
  const open = (
    <Link className="button button-secondary button-small" to={viewerTo(version)}>
      <Icon icon={ExternalLink} />
      {t('imageEnhancement.edit.openVersion')}
    </Link>
  );
  if (request.status === 'error' && request.data === null) {
    const noRecord = isApiClientError(request.error) && (request.error.status === 404 || request.error.code === 'image.version_not_found');
    return noRecord ? (
      <Alert tone="attention" title={t('imageEnhancement.edit.noRecordTitle')}>
        <p>{t('imageEnhancement.edit.noRecordText')}</p>
        {open}
      </Alert>
    ) : (
      <ErrorBlock error={request.error} onRetry={request.reload} />
    );
  }
  if (request.data === null) return request.status === 'loading' ? <LoadingIndicator /> : null;
  const { plan, example } = request.data;
  if (plan === null || (plan.kind === 'composite' && example === null)) {
    return (
      <Alert tone="attention" title={t('imageEnhancement.edit.unreadableTitle')}>
        <p>{t(plan === null ? 'imageEnhancement.edit.unreadableText' : 'imageEnhancement.edit.unknownComposite')}</p>
        {open}
      </Alert>
    );
  }
  return (
    <Alert tone="info" title={t('imageEnhancement.edit.title')}>
      <p>{t(`imageEnhancement.edit.text.${plan.kind}`)}</p>
      <p>{t('imageEnhancement.edit.saveNew')}</p>
      {skipped > 0 && <p>{t('imageEnhancement.versions.skipped', { count: skipped })}</p>}
      {open}
    </Alert>
  );
}

/** The editor, the preview and the saved versions of one product. */
function Workspace({ services, product, operations }: WorkspaceProps) {
  const { t, formatNumber } = useI18n();
  const canProcess = useCan('images.process');
  const names = useNames();
  const [context] = useSearchParams();
  const viewerTo = (id: string): To => viewerLinkTo(context, id);
  const galleryTo: To = { pathname: GALLERY_PATH, search: `?type=${ENHANCED_TYPE}` };
  const [steps, setSteps] = useState<readonly EditorStep[]>([]);
  const [view, setView] = useState<View>('enhanced');
  const [save, setSave] = useState<SaveState>({ status: 'idle' });
  const [notice, setNotice] = useState<string | null>(null);
  const [mode, setMode] = useState<Mode>('chain');
  const [draft, setDraft] = useState<Draft>(EMPTY_DRAFT);
  const [compositeDraft, setCompositeDraft] = useState<CompositeDraft>(EMPTY_COMPOSITE_DRAFT);
  const [recipeNotice, setRecipeNotice] = useState<string | null>(null);
  const [stored, setStored] = useState<string | null>(null);
  // The steps after the combination and the files of an edited version (task 273), one set per mode.
  const [compositionPost, setCompositionPost] = useState<readonly EditorStep[]>([]);
  const [compositePost, setCompositePost] = useState<readonly EditorStep[]>([]);
  const [compositionPinned, setCompositionPinned] = useState<Sources | null>(null);
  const [compositePinned, setCompositePinned] = useState<CompositeSources | null>(null);
  const keys = useRef(0);
  const nextKey = useCallback(() => {
    keys.current += 1;
    return keys.current;
  }, []);
  const [side] = useState(previewSide);
  const { composition, composite } = services;
  const reserveKeys = useCallback((count: number) => {
    const first = keys.current + 1;
    keys.current += count;
    return first;
  }, []);
  const loadRecipe = (recipe: Recipe, origin: Origin) => {
    const loaded = draftFromRecipe(recipe, origin, operations.operations, reserveKeys(stepCount(recipe)));
    setDraft(loaded.draft);
    setStored(null);
    setCompositionPinned(null);
    setRecipeNotice(loaded.skipped > 0 ? t('imageEnhancement.composition.skipped', { count: loaded.skipped }) : null);
    setMode('composition');
  };

  // Editing a stored version (task 273): its record prefills the editor once, with its sources.
  const editParam = context.get(EDIT_PARAM);
  const editId = editParam !== null && IDENTIFIER.test(editParam) ? editParam : null;
  const { getProcessingOf: readRecord } = services.api;
  const loadEdit = useCallback(
    async (signal: AbortSignal): Promise<EditLoad | null> => {
      if (editId === null || readRecord === undefined) return null;
      const entry = await readRecord(product.id, editId, { signal });
      const plan = editPlanOf(entry);
      const example =
        plan?.kind === 'composite' && composite !== undefined
          ? compositeExampleOf(plan.recipe, (await composite.getComposites({ signal })).examples)
          : null;
      return { plan, example };
    },
    [editId, readRecord, product.id, composite],
  );
  const edited = useRequest(loadEdit);
  const [editSkipped, setEditSkipped] = useState(0);
  const applied = useRef<string | null>(null);
  useEffect(() => {
    if (edited.status !== 'success' || edited.data === null || editId === null || applied.current === editId) return;
    applied.current = editId;
    const { plan, example } = edited.data;
    if (plan === null) return;
    let skipped = 0;
    const load = (chain: readonly ChainStep[]): EditorStep[] => {
      const loaded = stepsFromChain(chain, operations.operations, keys.current + 1);
      keys.current += chain.length;
      skipped += loaded.skipped;
      return loaded.steps;
    };
    if (plan.kind === 'chain') {
      setSteps(load(plan.chain));
      setMode('chain');
    } else if (plan.kind === 'composition') {
      const loaded = draftFromRecipe(plan.recipe, { kind: 'custom' }, operations.operations, reserveKeys(stepCount(plan.recipe)));
      skipped += loaded.skipped;
      setDraft(loaded.draft);
      setCompositionPost(load(plan.post));
      setCompositionPinned(plan.sources);
      setMode('composition');
    } else if (example !== null) {
      setCompositeDraft({ example: example.id, mode: plan.recipe.mode });
      setCompositePost(load(plan.post));
      setCompositePinned(plan.sources);
      setMode('composite');
    }
    setEditSkipped(skipped);
  }, [edited, editId, operations.operations, reserveKeys]);

  const loadVersions = useCallback(
    (signal: AbortSignal) => services.api.getEnhancements(product.id, { signal }).then((list) => list.items),
    [services.api, product.id],
  );
  const versions = useRequest(loadVersions);
  const { getProcessingHistory: readHistory, reapplyProcessing: reapplyChain, deleteDerivedVersion: removeVersion, getProducts } = services.api;
  const historyApi: ProcessingHistoryApi | null = useMemo(
    () =>
      readHistory === undefined || reapplyChain === undefined || removeVersion === undefined
        ? null
        : { getProcessingHistory: readHistory, reapplyProcessing: reapplyChain, deleteDerivedVersion: removeVersion, getImageOperations: services.api.getImageOperations },
    [readHistory, reapplyChain, removeVersion, services.api.getImageOperations],
  );
  const pickerApi = useMemo(() => (getProducts === undefined ? undefined : { getProducts }), [getProducts]);
  const pickerBase = useMemo(
    () => ({ id: product.id, satellite: product.satellite, channel: product.channel, region: product.region }),
    [product.id, product.satellite, product.channel, product.region],
  );
  const loadTables = useCallback((signal: AbortSignal) => services.api.getImageTables({ signal }), [services.api]);
  const tables = useRequest(loadTables);
  const tableServices = useMemo(
    () => ({ importTable: services.api.importImageTable, deleteTable: services.api.deleteImageTable }),
    [services.api],
  );

  const { getImageTables2d, importImageTable2d, deleteImageTable2d } = services.api;
  const tables2d = useMemo<Table2dServices | undefined>(
    () =>
      getImageTables2d === undefined || importImageTable2d === undefined || deleteImageTable2d === undefined
        ? undefined
        : { list: getImageTables2d, importTable: importImageTable2d, deleteTable: deleteImageTable2d },
    [getImageTables2d, importImageTable2d, deleteImageTable2d],
  );

  const valid = steps.every((step) => {
    const operation = operations.operations.find((candidate) => candidate.id === step.id);
    return operation !== undefined && Object.keys(stepProblems(operation, step)).length === 0;
  });
  const body = useMemo(() => chainBody(steps, operations.operations), [steps, operations.operations]);
  const preview = usePreview({
    productId: product.id,
    chain: body,
    maxSide: side,
    enabled: valid && mode === 'chain',
    fetcher: services.fetcher,
    debounceMs: services.debounceMs,
    busyDelayMs: services.busyDelayMs,
  });

  const fetchHistogram = services.api.getHistogram;
  const askHistogram = useMemo(
    () =>
      fetchHistogram === undefined
        ? undefined
        : (chain: readonly ChainStep[], maxSide: number, bins: number, signal: AbortSignal) =>
            fetchHistogram(product.id, chain, maxSide, bins, { signal }),
    [fetchHistogram, product.id],
  );

  const problems = useMemo(() => {
    const failure = preview.status === 'error' ? preview.error : save.status === 'error' ? save.error : null;
    return isApiClientError(failure) && failure.code === 'image.invalid_chain' ? sortProblems(failure.fields) : NO_PROBLEMS;
  }, [preview, save]);

  const change = (next: readonly EditorStep[]) => {
    setSteps(next);
    setNotice(null);
    if (save.status === 'error') setSave({ status: 'idle' });
  };

  let reason: string | null = null;
  if (steps.length === 0) reason = t('imageEnhancement.save.reasonEmpty');
  else if (!valid) reason = t('imageEnhancement.save.reasonInvalid');
  else if (save.status === 'saving') reason = t('imageEnhancement.save.reasonSaving');

  const store = () => {
    setSave({ status: 'saving' });
    services.api.saveEnhancement(product.id, body).then(
      (result) => {
        setSave({ status: 'saved', result });
        versions.reload();
      },
      (error: unknown) => {
        setSave({ status: 'error', error });
      },
    );
  };

  const saveError = save.status === 'error' ? save.error : null;
  const invalidChain = isApiClientError(saveError) && saveError.code === 'image.invalid_chain';

  const chainColumns = (
    <div className="enhance-columns">
      <div className="enhance-column">
        <PreviewPanel
          product={product}
          preview={preview}
          view={view}
          onView={setView}
          side={side}
          fetcher={services.fetcher}
          retryDelayMs={services.retryDelayMs}
        />
        <HistogramPanel
          productId={product.id}
          chain={body}
          maxSide={side}
          enabled={valid && mode === 'chain'}
          ask={askHistogram}
          debounceMs={services.debounceMs}
        />
      </div>
      <div className="enhance-column">
        <ChainEditor
          operations={operations.operations}
          maxSteps={operations.maxSteps}
          steps={steps}
          onChange={change}
          nextKey={nextKey}
          serverProblems={problems}
          names={names}
          catalog={tables}
        />
        <TablesPanel request={tables} services={tableServices} tables2d={tables2d} />
        <Card>
          <CardBody>
            <div className="enhance-save">
              <Button
                variant="primary"
                onClick={store}
                disabled={reason !== null}
                aria-describedby={reason === null ? undefined : 'enhance-save-reason'}
              >
                <Icon icon={Save} />
                {t('imageEnhancement.save.action')}
              </Button>
              {reason !== null && (
                <p id="enhance-save-reason" className="enhance-note">
                  {reason}
                </p>
              )}
            </div>
            <p className="enhance-note">{t('imageEnhancement.save.help')}</p>
            {save.status === 'saving' && <LoadingIndicator />}
            {saveError !== null && !invalidChain && (
              <ErrorBlock
                error={saveError}
                onRetry={() => {
                  store();
                }}
              />
            )}
            {invalidChain && <Alert tone="attention">{t('imageEnhancement.save.invalidChain')}</Alert>}
            {notice !== null && <Alert tone="attention">{notice}</Alert>}
            {save.status === 'saved' && (
              <Alert tone="success" title={t(save.result.created ? 'imageEnhancement.save.createdTitle' : 'imageEnhancement.save.existedTitle')}>
                <p>{t(save.result.created ? 'imageEnhancement.save.createdText' : 'imageEnhancement.save.existedText')}</p>
                <dl className="enhance-saved-facts">
                  <dt>{t('imageEnhancement.save.fileName')}</dt>
                  <dd>{save.result.version.fileName}</dd>
                  <dt>{t('imageEnhancement.save.dimensions')}</dt>
                  <dd>
                    {save.result.version.widthPx !== null && save.result.version.heightPx !== null
                      ? `${formatNumber(save.result.version.widthPx)} × ${formatNumber(save.result.version.heightPx)} px`
                      : t('imageEnhancement.save.unknown')}
                  </dd>
                  <dt>{t('imageEnhancement.save.bitDepth')}</dt>
                  <dd>
                    {save.result.version.bitDepth === null
                      ? t('imageEnhancement.save.unknown')
                      : t('imageEnhancement.versions.bits', { bits: save.result.version.bitDepth })}
                  </dd>
                  {save.result.version.channels > 1 && (
                    <>
                      <dt>{t('imageEnhancement.save.colour')}</dt>
                      <dd>{t(`imageEnhancement.versions.channels.${String(save.result.version.channels) as '3' | '4'}`)}</dd>
                    </>
                  )}
                  <dt>{t('imageEnhancement.save.size')}</dt>
                  <dd>{formatBytes(save.result.version.sizeBytes, formatNumber)}</dd>
                  <dt>{t('imageEnhancement.save.checksum', { algorithm: save.result.version.checksumAlgorithm })}</dt>
                  <dd>
                    <code className="enhance-checksum">{save.result.version.checksum}</code>
                  </dd>
                </dl>
                {save.result.version.chain !== null && (
                  <ChainSummary chain={save.result.version.chain} operations={operations.operations} names={names} />
                )}
                <p>
                  {t('imageEnhancement.versions.listedInGallery')}{' '}
                  <Link to={galleryTo}>{t('imageEnhancement.versions.openGallery')}</Link>
                </p>
                <div className="enhance-version-actions">
                  <Link className="button button-secondary button-small" to={viewerTo(save.result.version.id)}>
                    <Icon icon={ExternalLink} />
                    {t('imageEnhancement.versions.openViewer')}
                  </Link>
                  <Can permission="images.export">
                  <a className="button button-secondary button-small" href={versionDownloadUrl(product.id, save.result.version.id)} download>
                    {t('imageEnhancement.versions.download')}
                  </a>
                  </Can>
                </div>
              </Alert>
            )}
          </CardBody>
        </Card>
      </div>
    </div>
  );

  return (
    <div className="enhance-layout">
      <Alert tone="info">{t('imageEnhancement.untouched')}</Alert>
      {editId !== null && <EditBanner request={edited} version={editId} skipped={editSkipped} viewerTo={viewerTo} />}
      {product.derivedFrom !== undefined && (
        <Alert tone="info" title={t('imageEnhancement.derivedProduct.title')}>
          <p>{t('imageEnhancement.derivedProduct.text')}</p>
          <Link className="button button-secondary button-small" to={viewerTo(product.derivedFrom)}>
            {t('imageEnhancement.derivedProduct.openOriginal')}
          </Link>
        </Alert>
      )}
      {!canProcess ? null : composition === undefined && composite === undefined ? (
        chainColumns
      ) : (
        <>
          <Tabs
            label={t('imageEnhancement.mode.label')}
            idPrefix="enhance-mode"
            items={[
              { id: 'chain', label: t('imageEnhancement.mode.chain'), icon: SlidersHorizontal },
              ...(composition === undefined ? [] : [{ id: 'composition', label: t('imageEnhancement.mode.composition'), icon: Layers }]),
              ...(composite === undefined ? [] : [{ id: 'composite', label: t('imageEnhancement.mode.composite'), icon: Blend }]),
            ]}
            selected={mode}
            onSelect={(id) => {
              setMode(id === 'composition' ? 'composition' : id === 'composite' ? 'composite' : 'chain');
            }}
          />
          <TabPanel idPrefix="enhance-mode" id="chain" selected={mode === 'chain'}>
            {mode === 'chain' && chainColumns}
          </TabPanel>
          {composition !== undefined && (
          <TabPanel idPrefix="enhance-mode" id="composition" selected={mode === 'composition'}>
            {mode === 'composition' &&
              (product.derivedFrom !== undefined ? (
                <Card>
                  <CardBody>
                    <EmptyState icon={Layers} title={t('imageEnhancement.composition.derivedTitle')}>
                      {t('imageEnhancement.composition.derivedText')}
                    </EmptyState>
                  </CardBody>
                </Card>
              ) : (
                <CompositionPanel
                  composition={composition}
                  fetcher={services.fetcher}
                  debounceMs={services.debounceMs}
                  busyDelayMs={services.busyDelayMs}
                  product={product}
                  operations={operations}
                  tables={tables}
                  names={names}
                  draft={draft}
                  setDraft={setDraft}
                  nextKey={nextKey}
                  onLoadRecipe={loadRecipe}
                  notice={recipeNotice}
                  side={side}
                  post={compositionPost}
                  onPost={setCompositionPost}
                  pinned={compositionPinned}
                  onUnpin={() => {
                    setCompositionPinned(null);
                  }}
                  onStored={(id) => {
                    setStored(id);
                    versions.reload();
                  }}
                  viewerTo={viewerTo}
                  galleryTo={galleryTo}
                />
              ))}
          </TabPanel>
          )}
          {composite !== undefined && (
          <TabPanel idPrefix="enhance-mode" id="composite" selected={mode === 'composite'}>
            {mode === 'composite' &&
              (product.derivedFrom !== undefined ? (
                <Card>
                  <CardBody>
                    <EmptyState icon={Blend} title={t('imageEnhancement.composite.derivedTitle')}>
                      {t('imageEnhancement.composite.derivedText')}
                    </EmptyState>
                  </CardBody>
                </Card>
              ) : (
                <CompositePanel
                  composite={composite}
                  fetcher={services.fetcher}
                  debounceMs={services.debounceMs}
                  busyDelayMs={services.busyDelayMs}
                  product={product}
                  draft={compositeDraft}
                  setDraft={setCompositeDraft}
                  side={side}
                  operations={operations}
                  names={names}
                  tables={tables}
                  nextKey={nextKey}
                  post={compositePost}
                  onPost={setCompositePost}
                  pinned={compositePinned}
                  onUnpin={() => {
                    setCompositePinned(null);
                  }}
                  onStored={(id) => {
                    setStored(id);
                    versions.reload();
                  }}
                  viewerTo={viewerTo}
                  galleryTo={galleryTo}
                />
              ))}
          </TabPanel>
          )}
        </>
      )}
      <SavedVersions
        productId={product.id}
        request={versions}
        operations={operations.operations}
        names={names}
        highlight={mode === 'composition' || mode === 'composite' ? stored : save.status === 'saved' ? save.result.version.id : null}
        viewerTo={viewerTo}
        galleryTo={galleryTo}
        onLoadRecipe={
          composition === undefined
            ? undefined
            : (recipe) => {
                loadRecipe(recipe, { kind: 'custom' });
              }
        }
        onLoad={(chain) => {
          const loaded = stepsFromChain(chain, operations.operations, keys.current + 1);
          keys.current += chain.length;
          setSteps(loaded.steps);
          setSave({ status: 'idle' });
          setNotice(loaded.skipped > 0 ? t('imageEnhancement.versions.skipped', { count: loaded.skipped }) : null);
        }}
      />
      {historyApi !== null && (
        <ProcessingHistory
          productId={product.id}
          api={historyApi}
          pickerApi={pickerApi}
          base={pickerBase}
          viewerTo={viewerTo}
          onChanged={versions.reload}
        />
      )}
    </div>
  );
}

/**
 * The Image Enhancement screen (task 096): the operator builds a chain of operations (invert, crop, rotate, flip,
 * levels, and what later tasks add; the forms are generated from the descriptors the server sends), sees the picture
 * it makes beside the original, and stores it as a derived version with its chain recorded. The original is never
 * modified. The product is in the address (`?product=<id>`), with the gallery parameters that lead back.
 */
export function ImageEnhancementPage({ services = APPLICATION_SERVICES }: { readonly services?: EnhancementServices }) {
  const { t, formatDateTime } = useI18n();
  const [params] = useSearchParams();
  const id = params.get('product');
  const valid = id !== null && IDENTIFIER.test(id);
  const loadProduct = useCallback(
    (signal: AbortSignal): Promise<ProductDetail | null> => (valid ? services.api.getProduct(id, { signal }) : Promise.resolve(null)),
    [services.api, valid, id],
  );
  const product = useRequest(loadProduct);
  const loadOperations = useCallback((signal: AbortSignal) => services.api.getImageOperations({ signal }), [services.api]);
  const operations = useRequest(loadOperations);

  const back = galleryParams(params);
  const galleryTo = back.toString() === '' ? GALLERY_PATH : `${GALLERY_PATH}?${back.toString()}`;
  const viewerSearch = new URLSearchParams(back);
  if (valid) viewerSearch.set('product', id);
  const header = (
    <PageHeader
      title={t('modules.imageEnhancement')}
      subtitle={t('imageEnhancement.intro')}
      actions={
        <Link
          className="button button-secondary button-small"
          to={valid ? { pathname: VIEWER_PATH, search: `?${viewerSearch.toString()}` } : galleryTo}
        >
          <Icon icon={ArrowLeft} />
          {t(valid ? 'imageEnhancement.backToViewer' : 'imageEnhancement.backToGallery')}
        </Link>
      }
    />
  );

  const missing =
    !valid ||
    (product.status === 'success' && product.data === null) ||
    (product.status === 'error' &&
      isApiClientError(product.error) &&
      (product.error.status === 404 || product.error.code === 'image.invalid_identifier'));
  let body;
  if (missing) {
    body = (
      <Card>
        <CardBody>
          <EmptyState
            icon={ImageOff}
            title={t(id === null ? 'imageEnhancement.noProductTitle' : 'imageEnhancement.notFoundTitle')}
            action={
              <Link className="button button-secondary" to={galleryTo}>
                {t('imageEnhancement.backToGallery')}
              </Link>
            }
          >
            {t(id === null ? 'imageEnhancement.noProductText' : 'imageEnhancement.notFoundText')}
          </EmptyState>
        </CardBody>
      </Card>
    );
  } else if (product.status === 'error' && product.data === null) {
    body = <ErrorBlock error={product.error} onRetry={product.reload} />;
  } else if (operations.status === 'error' && operations.data === null) {
    const notImplemented =
      isApiClientError(operations.error) && (operations.error.status === 501 || operations.error.code === 'api.not_implemented');
    body = notImplemented ? (
      <Card>
        <CardBody>
          <EmptyState
            icon={ImageOff}
            badge={<StateBadge state="Not Implemented" />}
            title={t('imageEnhancement.notImplementedTitle')}
          >
            {t('imageEnhancement.notImplementedText')}
          </EmptyState>
        </CardBody>
      </Card>
    ) : (
      <ErrorBlock error={operations.error} onRetry={operations.reload} />
    );
  } else if (product.data === null || product.data.id !== id || operations.data === null) {
    body = <LoadingIndicator />;
  } else if (product.data.media !== 'image') {
    body = (
      <Card>
        <CardBody>
          <EmptyState icon={ImageOff} title={t('imageEnhancement.notAnImageTitle')}>
            {t('imageEnhancement.notAnImageText')}
          </EmptyState>
        </CardBody>
      </Card>
    );
  } else {
    const { data } = product;
    body = (
      <>
        <section className="enhance-product" aria-label={t('imageEnhancement.productLabel')}>
          <strong>
            {data.satellite ?? t('gallery.unknown')} · {data.channel === null ? t('gallery.unknown') : t('gallery.channel', { channel: data.channel })}
          </strong>
          {data.region !== null && <span> · {data.region}</span>}
          <span>
            {' · '}
            <time dateTime={data.time}>{formatDateTime(new Date(data.time), 'utc')}</time>
          </span>
        </section>
        <Workspace key={data.id} services={services} product={data} operations={operations.data} />
      </>
    );
  }
  return (
    <div className="enhance-page">
      {header}
      {body}
    </div>
  );
}
