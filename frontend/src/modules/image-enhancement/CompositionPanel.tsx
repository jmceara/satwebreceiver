// SPDX-License-Identifier: GPL-3.0-or-later

import { ExternalLink, Palette } from 'lucide-react';
import { useCallback, useMemo, useState, type Dispatch, type SetStateAction } from 'react';
import { Link, type To } from 'react-router';

import {
  ROLES,
  previewComposition,
  type CompositionServices,
  type Recipe,
  type Role,
  type SavedComposition,
  type Sources,
} from '../../api/composition';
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
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { formatBytes } from '../../components/bytes';
import { useI18n } from '../../i18n/useI18n';
import { AfterCombination } from './AfterCombination';
import { chainBody, stepProblems, type EditorStep } from './chain';
import {
  NO_COMPOSITION_PROBLEMS,
  channelsOf,
  recipeBody,
  scanRecipe,
  sortCompositionProblems,
  sourcesOf,
  type Draft,
  type Origin,
} from './composition';
import { CompositionPreview } from './CompositionPreview';
import { CompositionRoles, useRoleLabel } from './CompositionRoles';
import { RecipeCard } from './RecipeCard';
import { usePictureRequest } from './usePreview';
import type { Names } from './useNames';

type SaveState =
  | { readonly status: 'idle' }
  | { readonly status: 'saving' }
  | { readonly status: 'saved'; readonly result: SavedComposition }
  | { readonly status: 'error'; readonly error: unknown };

interface CompositionPanelProps {
  readonly composition: CompositionServices;
  /** Replaces `fetch` for the preview (tests). */
  readonly fetcher?: typeof fetch | undefined;
  readonly debounceMs?: number | undefined;
  readonly busyDelayMs?: number | undefined;
  /** The product the screen was opened for: the scan its siblings belong to is the scan the sources are taken from. */
  readonly product: ProductDetail;
  readonly operations: OperationList;
  readonly tables: RequestResult<ImageTables>;
  readonly names: Names;
  readonly draft: Draft;
  readonly setDraft: Dispatch<SetStateAction<Draft>>;
  readonly nextKey: () => number;
  /** Loads a recipe into the editor, keys and all; the screen holds the editor so a recipe of the saved versions can be loaded too. */
  readonly onLoadRecipe: (recipe: Recipe, origin: Origin) => void;
  /** Something to say about the last recipe loaded (steps of an operation the server does not know were left out). */
  readonly notice: string | null;
  /** The longest side of the preview. */
  readonly side: number;
  /** A composition was stored: the list of saved versions is read again. */
  readonly onStored: (id: string) => void;
  readonly viewerTo: (id: string) => To;
  readonly galleryTo: To;
  /** The steps applied after the combination (task 273): the map overlay and the legend band. */
  readonly post: readonly EditorStep[];
  readonly onPost: (steps: readonly EditorStep[]) => void;
  /**
   * The files the edited version was made from (task 273): used as the sources instead of the files the scan gives, until the
   * operator chooses another channel or recipe (`onUnpin`).
   */
  readonly pinned?: Sources | null | undefined;
  readonly onUnpin?: (() => void) | undefined;
}

const stageValid = (steps: readonly EditorStep[], operations: OperationList): boolean =>
  steps.every((step) => {
    const operation = operations.operations.find((candidate) => candidate.id === step.id);
    return operation !== undefined && Object.keys(stepProblems(operation, step)).length === 0;
  });

/**
 * The RGB composition on the Image Enhancement screen (task 104). The product the screen was opened for is the anchor: the
 * originals of its scan are the sources. The operator picks a recipe or a channel for each role, sees the picture the three
 * channels make, and stores it as a derived version linked to all its sources. Nothing is stored by looking at it.
 */
export function CompositionPanel(props: CompositionPanelProps) {
  const { composition, product, operations, draft, setDraft, tables, names, nextKey, side } = props;
  const { t, formatNumber } = useI18n();
  const roleLabel = useRoleLabel();
  const [save, setSave] = useState<SaveState>({ status: 'idle' });
  const [recipeFailure, setRecipeFailure] = useState<unknown>(null);

  const loadCatalog = useCallback((signal: AbortSignal) => composition.getCompositions({ signal }), [composition]);
  const catalog = useRequest(loadCatalog);
  const loadSiblings = useCallback((signal: AbortSignal) => composition.getScanSiblings(product.id, { signal }), [composition, product.id]);
  const siblings = useRequest(loadSiblings);

  // The files of the scan are looked for again when a channel changes; the steps do not matter to them.
  const channels = channelsOf(draft);
  const channelKey = channels === null ? '' : ROLES.map((role) => channels[role]).join('\u0001');
  const loadResolution = useCallback(
    (signal: AbortSignal) => {
      if (channelKey === '') return Promise.resolve(null);
      const [red = '', green = '', blue = ''] = channelKey.split('\u0001');
      return composition.resolve({ recipe: scanRecipe({ red, green, blue }) }, product.id, { signal });
    },
    [composition, product.id, channelKey],
  );
  const resolution = useRequest(loadResolution);
  const resolved = resolution.status === 'success' ? resolution.data : null;
  const resolving = channels !== null && resolution.status === 'loading';
  const pinned = props.pinned ?? null;
  const sources = pinned ?? sourcesOf(resolved);
  const toleranceSeconds = catalog.data?.toleranceSeconds ?? siblings.data?.toleranceSeconds ?? 60;

  const valid =
    ROLES.every((role) => stageValid(draft.roles[role].steps, operations)) && stageValid(draft.finish, operations) && stageValid(props.post, operations);
  const post = useMemo(() => chainBody(props.post, operations.operations), [props.post, operations.operations]);
  const unnamed = t('imageEnhancement.composition.unnamed');

  // What the preview asks for is the recipe without its name and description: typing a name does not make a new picture.
  const previewRecipe = useMemo(() => recipeBody({ ...draft, name: '', description: '' }, operations.operations, 'preview'), [draft, operations.operations]);
  const body = JSON.stringify({ recipe: previewRecipe, sources, post });
  const { fetcher } = props;
  const ask = useCallback(
    (signal: AbortSignal) => {
      const parsed = JSON.parse(body) as { recipe: Recipe; sources: Sources; post: ChainStep[] };
      return previewComposition(parsed.recipe, parsed.sources, side, signal, fetcher, parsed.post);
    },
    [body, side, fetcher],
  );
  const preview = usePictureRequest({
    identity: `${String(side)}|${body}`,
    ask,
    idle: sources === null,
    enabled: valid,
    debounceMs: props.debounceMs,
    busyDelayMs: props.busyDelayMs,
  });

  const problems = useMemo(() => {
    const failure = save.status === 'error' ? save.error : recipeFailure !== null ? recipeFailure : preview.status === 'error' ? preview.error : null;
    return isApiClientError(failure) ? sortCompositionProblems(failure.code, failure.fields) : NO_COMPOSITION_PROBLEMS;
  }, [save, recipeFailure, preview]);

  const edit = (change: (current: Draft) => Draft) => {
    setDraft(change);
    setRecipeFailure(null);
    if (save.status === 'error' || save.status === 'saved') setSave({ status: 'idle' });
  };

  let reason: string | null = null;
  if (channels === null) reason = t('imageEnhancement.composition.save.reasonChannels');
  else if (resolving) reason = t('imageEnhancement.composition.save.reasonLooking');
  else if (sources === null) reason = t('imageEnhancement.composition.save.reasonSources');
  else if (!valid) reason = t('imageEnhancement.save.reasonInvalid');
  else if (save.status === 'saving') reason = t('imageEnhancement.save.reasonSaving');

  const store = () => {
    if (sources === null) return;
    setSave({ status: 'saving' });
    composition.saveComposition(recipeBody(draft, operations.operations, unnamed), sources, post).then(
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
    (saveError.code === 'image.invalid_recipe' || saveError.code === 'image.composition_mismatch' || saveError.code === 'image.invalid_chain');
  const result = save.status === 'saved' ? save.result : null;

  return (
    <div className="enhance-columns">
      <div className="enhance-column">
        <CompositionPreview preview={preview} channels={channels} resolution={resolved} resolving={resolving} paused={!valid} roleLabel={roleLabel} />
      </div>
      <div className="enhance-column">
        {props.notice !== null && <Alert tone="attention">{props.notice}</Alert>}
        {pinned !== null && <Alert tone="info">{t('imageEnhancement.edit.pinned')}</Alert>}
        <RecipeCard
          catalog={catalog}
          draft={draft}
          onChoose={(origin, recipe) => {
            if (recipe !== null) {
              setRecipeFailure(null);
              setSave({ status: 'idle' });
              props.onLoadRecipe(recipe, origin);
            } else {
              edit((current) => ({ ...current, origin }));
            }
          }}
          onName={(name) => {
            edit((current) => ({ ...current, name }));
          }}
          onDescription={(description) => {
            edit((current) => ({ ...current, description }));
          }}
          services={composition}
          recipe={() => recipeBody(draft, operations.operations, unnamed)}
          editorReason={
            channels === null ? t('imageEnhancement.composition.save.reasonChannels') : !valid ? t('imageEnhancement.save.reasonInvalid') : null
          }
          problems={problems}
          onRefused={(error) => {
            setRecipeFailure(error);
          }}
          onChanged={catalog.reload}
        />
        <CompositionRoles
          draft={draft}
          onChannel={(role: Role, channel: string) => {
            props.onUnpin?.();
            edit((current) => ({ ...current, roles: { ...current.roles, [role]: { ...current.roles[role], channel } } }));
          }}
          onSteps={(stage, steps) => {
            edit((current) =>
              stage === 'finish' ? { ...current, finish: steps } : { ...current, roles: { ...current.roles, [stage]: { ...current.roles[stage], steps } } },
            );
          }}
          siblings={siblings}
          resolution={resolution}
          toleranceSeconds={toleranceSeconds}
          operations={operations}
          names={names}
          catalog={tables}
          nextKey={nextKey}
          problems={problems}
          viewerTo={props.viewerTo}
          roleLabel={roleLabel}
        />
        <AfterCombination
          operations={operations}
          steps={props.post}
          onChange={(steps) => {
            props.onPost(steps);
            if (save.status === 'error' || save.status === 'saved') setSave({ status: 'idle' });
          }}
          nextKey={nextKey}
          names={names}
          catalog={tables}
          failure={save.status === 'error' ? save.error : preview.status === 'error' ? preview.error : null}
        />
        <Card>
          <CardHeader title={t('imageEnhancement.composition.save.title')} />
          <CardBody>
            <div className="enhance-save">
              <Button
                variant="primary"
                onClick={store}
                disabled={reason !== null}
                aria-describedby={reason === null ? undefined : 'composition-save-reason'}
              >
                <Icon icon={Palette} />
                {t('imageEnhancement.composition.save.action')}
              </Button>
              {reason !== null && (
                <p id="composition-save-reason" className="enhance-note">
                  {reason}
                </p>
              )}
            </div>
            <p className="enhance-note">{t('imageEnhancement.composition.save.help')}</p>
            {save.status === 'saving' && <LoadingIndicator />}
            {saveError !== null && !handled && (
              <ErrorBlock
                error={saveError}
                onRetry={() => {
                  store();
                }}
              />
            )}
            {isApiClientError(saveError) && saveError.code === 'image.invalid_recipe' && (
              <Alert tone="attention">{t('imageEnhancement.composition.preview.invalidRecipe')}</Alert>
            )}
            {isApiClientError(saveError) && saveError.code === 'image.invalid_chain' && (
              <Alert tone="attention">{t('imageEnhancement.post.invalid')}</Alert>
            )}
            {isApiClientError(saveError) && saveError.code === 'image.composition_mismatch' && (
              <Alert tone="attention">{t('imageEnhancement.composition.preview.mismatch')}</Alert>
            )}
            {result !== null && (
              <Alert
                tone="success"
                title={t(result.created ? 'imageEnhancement.composition.save.createdTitle' : 'imageEnhancement.composition.save.existedTitle')}
              >
                <p>{t(result.created ? 'imageEnhancement.composition.save.createdText' : 'imageEnhancement.composition.save.existedText')}</p>
                <dl className="enhance-saved-facts">
                  <dt>{t('imageEnhancement.save.fileName')}</dt>
                  <dd>{result.version.fileName}</dd>
                  <dt>{t('imageEnhancement.save.dimensions')}</dt>
                  <dd>
                    {result.version.widthPx !== null && result.version.heightPx !== null
                      ? `${formatNumber(result.version.widthPx)} × ${formatNumber(result.version.heightPx)} px`
                      : t('imageEnhancement.save.unknown')}
                  </dd>
                  <dt>{t('imageEnhancement.composition.save.grid')}</dt>
                  <dd>{`${formatNumber(result.gridWidthPx)} × ${formatNumber(result.gridHeightPx)} px`}</dd>
                  <dt>{t('imageEnhancement.save.colour')}</dt>
                  <dd>{t('imageEnhancement.versions.channels.3')}</dd>
                  <dt>{t('imageEnhancement.save.size')}</dt>
                  <dd>{formatBytes(result.version.sizeBytes, formatNumber)}</dd>
                  <dt>{t('imageEnhancement.composition.save.parents')}</dt>
                  <dd>
                    <ul className="composition-parents">
                      {(result.version.parents ?? []).map((parent) => (
                        <li key={parent.role ?? parent.slot ?? parent.id}>
                          {parent.role === undefined ? (parent.slot ?? '') : roleLabel(parent.role)}
                          {parent.channel !== undefined && `: ${t('gallery.channel', { channel: parent.channel })}`}
                        </li>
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
