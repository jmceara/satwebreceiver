// SPDX-License-Identifier: GPL-3.0-or-later

import { ExternalLink, Layers } from 'lucide-react';
import { useCallback, useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import { Link, type To } from 'react-router';

import {
  INVALID_RECIPE,
  MISMATCH,
  NO_COMPOSITE_PROBLEMS,
  UNAVAILABLE,
  previewComposite,
  sortCompositeProblems,
  type CompositeMode,
  type CompositeRecipe,
  type CompositeServices,
  type CompositeSources,
  type SavedComposite,
} from '../../api/composite';
import type { ChainStep, OperationList } from '../../api/enhancement';
import { isApiClientError } from '../../api/errors';
import type { ImageTables } from '../../api/imageTables';
import { versionDownloadUrl } from '../../api/products';
import type { ProductDetail } from '../../api/types';
import { useRequest, type RequestResult } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { formatBytes } from '../../components/bytes';
import { useI18n } from '../../i18n/useI18n';
import { AfterCombination } from './AfterCombination';
import { chainBody, stepProblems, type EditorStep } from './chain';
import { modeValid, recipeWithMode, sourcesOfResolution, type CompositeDraft } from './composite';
import { CompositeModeControls } from './CompositeModeControls';
import { CompositePreview } from './CompositePreview';
import { CompositeSlots } from './CompositeSlots';
import { useCompositeExampleText, useCompositeProblemText, useSlotLabel } from './compositeText';
import { usePictureRequest } from './usePreview';
import type { Names } from './useNames';

type SaveState =
  | { readonly status: 'idle' }
  | { readonly status: 'saving' }
  | { readonly status: 'saved'; readonly result: SavedComposite }
  | { readonly status: 'error'; readonly error: unknown };

interface CompositePanelProps {
  readonly composite: CompositeServices;
  /** Replaces `fetch` for the preview (tests). */
  readonly fetcher?: typeof fetch | undefined;
  readonly debounceMs?: number | undefined;
  readonly busyDelayMs?: number | undefined;
  /** The product the screen was opened for: the scan it belongs to is the scan the sources are taken from. */
  readonly product: ProductDetail;
  /** What the operator has chosen; the screen holds it, so it survives a change of mode of the screen. */
  readonly draft: CompositeDraft;
  readonly setDraft: Dispatch<SetStateAction<CompositeDraft>>;
  /** The longest side of the preview. */
  readonly side: number;
  /** A composite was stored: the list of saved versions is read again. */
  readonly onStored: (id: string) => void;
  readonly viewerTo: (id: string) => To;
  readonly galleryTo: To;
  /** What the steps after the combination (task 273) need: the operations, their names, the tables and the keys of new steps. */
  readonly operations: OperationList;
  readonly names: Names;
  readonly tables: RequestResult<ImageTables>;
  readonly nextKey: () => number;
  /** The steps applied after the combination (task 273): the map overlay and the legend band. */
  readonly post: readonly EditorStep[];
  readonly onPost: (steps: readonly EditorStep[]) => void;
  /** The files the edited version was made from, by slot (task 273): used until the operator chooses another recipe. */
  readonly pinned?: CompositeSources | null | undefined;
  readonly onUnpin?: (() => void) | undefined;
}

/**
 * The blended and layered composites on the Image Enhancement screen (task 247). The product the screen was opened for is
 * the anchor: the originals of its scan are the sources. The operator picks a built-in recipe (a visual enhancement, never a
 * calibrated product), sees which file of the scan each of its renditions is made from, changes the mode (the opacity of a
 * blend, the key of a layer, the twilight of a day/night merge), watches the picture it makes and stores it as a derived
 * version linked to all its sources. Nothing is stored by looking at it.
 */
export function CompositePanel(props: CompositePanelProps) {
  const { composite, product, draft, setDraft, side, fetcher } = props;
  const { t, formatNumber } = useI18n();
  const exampleText = useCompositeExampleText();
  const problemText = useCompositeProblemText();
  const slotLabel = useSlotLabel();
  const [save, setSave] = useState<SaveState>({ status: 'idle' });

  const loadCatalog = useCallback((signal: AbortSignal) => composite.getComposites({ signal }), [composite]);
  const catalog = useRequest(loadCatalog);
  const example = catalog.data?.examples.find((candidate) => candidate.id === draft.example) ?? null;
  const limits = catalog.data?.limits ?? null;
  const mode: CompositeMode | null = example === null ? null : (draft.mode ?? example.recipe.mode);
  const recipe = useMemo<CompositeRecipe | null>(
    () => (example === null || mode === null ? null : recipeWithMode(example.recipe, mode)),
    [example, mode],
  );
  const toleranceSeconds = catalog.data?.toleranceSeconds ?? 60;

  // The files of the scan are looked for again when the recipe changes; its mode does not matter to them.
  const exampleId = draft.example === null || catalog.data === null ? '' : draft.example;
  const loadResolution = useCallback(
    (signal: AbortSignal) => (exampleId === '' ? Promise.resolve(null) : composite.resolve({ recipeId: exampleId }, product.id, { signal })),
    [composite, product.id, exampleId],
  );
  const resolution = useRequest(loadResolution);
  const resolved = resolution.status === 'success' ? resolution.data : null;
  const resolving = example !== null && resolution.status === 'loading';
  const pinned = props.pinned ?? null;
  const sources = pinned ?? sourcesOfResolution(resolved);
  const postValid = props.post.every((step) => {
    const operation = props.operations.operations.find((candidate) => candidate.id === step.id);
    return operation !== undefined && Object.keys(stepProblems(operation, step)).length === 0;
  });
  const valid = mode !== null && limits !== null && modeValid(mode, limits) && postValid;
  const post = useMemo(() => chainBody(props.post, props.operations.operations), [props.post, props.operations.operations]);

  const body = JSON.stringify({ recipe, sources, post });
  const ask = useCallback(
    (signal: AbortSignal) => {
      const parsed = JSON.parse(body) as {
        recipe: CompositeRecipe;
        sources: CompositeSources;
        post: ChainStep[];
      };
      return previewComposite(parsed.recipe, parsed.sources, side, signal, fetcher, parsed.post);
    },
    [body, side, fetcher],
  );
  const preview = usePictureRequest({
    identity: `${String(side)}|${body}`,
    ask,
    idle: recipe === null || sources === null,
    enabled: valid,
    debounceMs: props.debounceMs,
    busyDelayMs: props.busyDelayMs,
  });

  const failure = save.status === 'error' ? save.error : preview.status === 'error' ? preview.error : null;
  const problems = useMemo(
    () => (isApiClientError(failure) ? sortCompositeProblems(failure.code, failure.fields) : NO_COMPOSITE_PROBLEMS),
    [failure],
  );

  const choose = (id: string) => {
    setDraft({ example: id === '' ? null : id, mode: null });
    props.onUnpin?.();
    setSave({ status: 'idle' });
  };
  const edit = (next: CompositeMode) => {
    setDraft((current) => ({ ...current, mode: next }));
    if (save.status === 'error' || save.status === 'saved') setSave({ status: 'idle' });
  };

  let reason: string | null = null;
  if (example === null) reason = t('imageEnhancement.composite.save.reasonRecipe');
  else if (resolving) reason = t('imageEnhancement.composition.save.reasonLooking');
  else if (sources === null) reason = t('imageEnhancement.composite.save.reasonSources');
  else if (!valid) reason = t('imageEnhancement.save.reasonInvalid');
  else if (save.status === 'saving') reason = t('imageEnhancement.save.reasonSaving');

  const store = () => {
    if (recipe === null || sources === null) return;
    setSave({ status: 'saving' });
    composite.saveComposite(recipe, sources, post).then(
      (result) => {
        setSave({ status: 'saved', result });
        props.onStored(result.version.id);
      },
      (error: unknown) => {
        setSave({ status: 'error', error });
      },
    );
  };

  const saveError = save.status === 'error' ? save.error : null;
  const handled =
    isApiClientError(saveError) &&
    (saveError.code === INVALID_RECIPE || saveError.code === MISMATCH || saveError.code === UNAVAILABLE || saveError.code === 'image.invalid_chain');
  const result = save.status === 'saved' ? save.result : null;

  let recipeBody;
  if (catalog.data === null) {
    recipeBody = catalog.status === 'error' ? <ErrorBlock error={catalog.error} onRetry={catalog.reload} /> : <LoadingIndicator />;
  } else {
    const { examples } = catalog.data;
    const text = example === null ? null : exampleText(example);
    recipeBody = (
      <div className="composition-recipe">
        <Field label={t('imageEnhancement.composite.recipe.choose')}>
          {(control) => (
            <Select
              id={control.id}
              aria-describedby={control['aria-describedby']}
              value={example === null ? '' : example.id}
              onChange={(event) => {
                choose(event.target.value);
              }}
            >
              <option value="">{t('imageEnhancement.composite.recipe.none')}</option>
              <optgroup label={t('imageEnhancement.composite.recipe.examples')}>
                {examples.map((candidate) => (
                  <option key={candidate.id} value={candidate.id}>
                    {exampleText(candidate).title}
                  </option>
                ))}
              </optgroup>
            </Select>
          )}
        </Field>
        {example !== null && text !== null && (
          <Alert tone="info" title={t('imageEnhancement.composite.recipe.exampleTitle')}>
            <p>{text.note}</p>
            <p>
              {t('imageEnhancement.composition.recipe.requires', {
                channels: example.requires.join(', '),
              })}
            </p>
            {example.credit != null && example.credit !== '' && (
              <p>
                {t('imageEnhancement.composition.recipe.credit', {
                  credit: example.credit,
                })}
              </p>
            )}
          </Alert>
        )}
        {problems.renditions.map((problem) => (
          <p key={`${problem.field}:${problem.code}`} className="field-error" role="alert">
            {problemText(problem)}
          </p>
        ))}
        {problems.general.map((problem) => (
          <p key={`${problem.field}:${problem.code}`} className="field-error" role="alert">
            {problemText(problem)}
          </p>
        ))}
      </div>
    );
  }

  return (
    <div className="enhance-columns">
      <div className="enhance-column">
        <CompositePreview
          preview={preview}
          mode={mode === null ? null : mode.type}
          title={example === null ? null : exampleText(example).title}
          resolving={resolving}
          complete={sources !== null}
          paused={!valid && example !== null}
        />
      </div>
      <div className="enhance-column">
        <Card>
          <CardHeader title={t('imageEnhancement.composite.recipe.title')} subtitle={t('imageEnhancement.composite.recipe.subtitle')} />
          <CardBody>{recipeBody}</CardBody>
        </Card>
        <CompositeSlots
          resolution={resolution}
          toleranceSeconds={toleranceSeconds}
          mode={mode === null ? null : mode.type}
          problems={problems}
          viewerTo={props.viewerTo}
        />
        {mode !== null && limits !== null && (
          <CompositeModeControls
            mode={mode}
            limits={limits}
            onChange={edit}
            problems={problems.mode}
            changed={example !== null && JSON.stringify(mode) !== JSON.stringify(example.recipe.mode)}
            onReset={() => {
              setDraft((current) => ({ ...current, mode: null }));
              setSave({ status: 'idle' });
            }}
          />
        )}
        {pinned !== null && <Alert tone="info">{t('imageEnhancement.edit.pinned')}</Alert>}
        <AfterCombination
          operations={props.operations}
          steps={props.post}
          onChange={(steps) => {
            props.onPost(steps);
            if (save.status === 'error' || save.status === 'saved') setSave({ status: 'idle' });
          }}
          nextKey={props.nextKey}
          names={props.names}
          catalog={props.tables}
          failure={failure}
        />
        <Card>
          <CardHeader title={t('imageEnhancement.composite.save.title')} />
          <CardBody>
            <div className="enhance-save">
              <Button
                variant="primary"
                onClick={store}
                disabled={reason !== null}
                aria-describedby={reason === null ? undefined : 'composite-save-reason'}
              >
                <Icon icon={Layers} />
                {t('imageEnhancement.composite.save.action')}
              </Button>
              {reason !== null && (
                <p id="composite-save-reason" className="enhance-note">
                  {reason}
                </p>
              )}
            </div>
            <p className="enhance-note">{t('imageEnhancement.composite.save.help')}</p>
            {save.status === 'saving' && <LoadingIndicator />}
            {saveError !== null && !handled && (
              <ErrorBlock
                error={saveError}
                onRetry={() => {
                  store();
                }}
              />
            )}
            {isApiClientError(saveError) && saveError.code === INVALID_RECIPE && (
              <Alert tone="attention">{t('imageEnhancement.composite.preview.invalidRecipe')}</Alert>
            )}
            {isApiClientError(saveError) && saveError.code === 'image.invalid_chain' && (
              <Alert tone="attention">{t('imageEnhancement.post.invalid')}</Alert>
            )}
            {isApiClientError(saveError) && saveError.code === MISMATCH && (
              <Alert tone="attention">{t('imageEnhancement.composite.preview.mismatch')}</Alert>
            )}
            {isApiClientError(saveError) && saveError.code === UNAVAILABLE && (
              <Alert tone="info" title={t('imageEnhancement.composite.preview.unavailableTitle')}>
                <p>{t('imageEnhancement.composite.preview.unavailableText')}</p>
                <p className="enhance-note">
                  {t('imageEnhancement.composite.preview.unavailableDetail', {
                    message: saveError.message,
                  })}
                </p>
              </Alert>
            )}
            {result !== null && (
              <Alert
                tone="success"
                title={t(result.created ? 'imageEnhancement.composite.save.createdTitle' : 'imageEnhancement.composite.save.existedTitle')}
              >
                <p>{t(result.created ? 'imageEnhancement.composite.save.createdText' : 'imageEnhancement.composite.save.existedText')}</p>
                <dl className="enhance-saved-facts">
                  <dt>{t('imageEnhancement.save.fileName')}</dt>
                  <dd>{result.version.fileName}</dd>
                  <dt>{t('imageEnhancement.save.dimensions')}</dt>
                  <dd>
                    {result.version.widthPx !== null && result.version.heightPx !== null
                      ? `${formatNumber(result.version.widthPx)} × ${formatNumber(result.version.heightPx)} px`
                      : t('imageEnhancement.save.unknown')}
                  </dd>
                  <dt>{t('imageEnhancement.save.colour')}</dt>
                  <dd>{t(result.version.channels === 4 ? 'imageEnhancement.versions.channels.4' : 'imageEnhancement.versions.channels.3')}</dd>
                  <dt>{t('imageEnhancement.save.size')}</dt>
                  <dd>{formatBytes(result.version.sizeBytes, formatNumber)}</dd>
                  <dt>{t('imageEnhancement.composition.save.parents')}</dt>
                  <dd>
                    <ul className="composition-parents">
                      {(result.version.parents ?? []).map((parent) => (
                        <li key={parent.slot ?? parent.role ?? parent.id}>{slotLabel(parent.slot ?? parent.role ?? '', parent.channel)}</li>
                      ))}
                    </ul>
                  </dd>
                </dl>
                <p>
                  {t('imageEnhancement.versions.listedInGallery')} <Link to={props.galleryTo}>{t('imageEnhancement.versions.openGallery')}</Link>
                </p>
                <div className="enhance-version-actions">
                  <Link className="button button-secondary button-small" to={props.viewerTo(result.version.id)}>
                    <Icon icon={ExternalLink} />
                    {t('imageEnhancement.versions.openViewer')}
                  </Link>
                  <Can permission="images.export">
                  <a className="button button-secondary button-small" href={versionDownloadUrl(product.id, result.version.id)} download>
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
}
