// SPDX-License-Identifier: GPL-3.0-or-later

import { Save, Trash2 } from 'lucide-react';
import { useId, useState } from 'react';

import type { CompositionCatalog, CompositionServices, ExampleRecipe, Recipe, SavedRecipe } from '../../api/composition';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { RequestResult } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Textarea } from '../../components/Textarea';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { recipeIdFromName, type CompositionProblems, type Draft, type Origin } from './composition';
import { useRecipeProblemText } from './reasons';

/** The identifier the select gives an origin. */
function valueOf(origin: Origin): string {
  return origin.kind === 'custom' ? 'custom' : `${origin.kind}:${origin.id}`;
}

/** What the title and the note of an example read as: the translation of its identifier, else what the server sent. */
export function useExampleText(): (example: ExampleRecipe) => { readonly title: string; readonly note: string } {
  const { t, has } = useI18n();
  return (example) => {
    const base = `imageEnhancement.composition.examples.${example.id}`;
    return {
      title: has(`${base}.title`) ? t(`${base}.title` as TranslationKey) : example.title,
      note: has(`${base}.note`) ? t(`${base}.note` as TranslationKey) : example.note,
    };
  };
}

type Outcome =
  | { readonly status: 'idle' }
  | { readonly status: 'saving' }
  | { readonly status: 'saved'; readonly id: string; readonly created: boolean }
  | { readonly status: 'deleted'; readonly name: string }
  | { readonly status: 'error'; readonly error: unknown };

interface RecipeCardProps {
  readonly catalog: RequestResult<CompositionCatalog>;
  readonly draft: Draft;
  /** Loads the recipe of an origin into the editor (`null` for a custom one: the editor is kept as it is). */
  readonly onChoose: (origin: Origin, recipe: Recipe | null) => void;
  readonly onName: (name: string) => void;
  readonly onDescription: (description: string) => void;
  readonly services: Pick<CompositionServices, 'putRecipe' | 'deleteRecipe'>;
  /** The recipe in the editor, named by the operator. */
  readonly recipe: () => Recipe;
  /** Why the recipe cannot be saved from what the editor holds, or `null`. */
  readonly editorReason: string | null;
  readonly problems: CompositionProblems;
  /** Tells the screen what the server refused in a recipe it was asked to save, so the roles and steps are marked. */
  readonly onRefused: (error: unknown) => void;
  /** The library changed: its recipes are read again. */
  readonly onChanged: () => void;
}

/**
 * The recipe of the composition (task 104): chosen from the built-in examples (always labelled as examples, never as
 * calibrated products), from the recipes the operator saved, or built here; named and described; saved into the library
 * or removed from it. Saving over an identifier that is taken asks first.
 */
export function RecipeCard({ catalog, draft, onChoose, onName, onDescription, services, recipe, editorReason, problems, onRefused, onChanged }: RecipeCardProps) {
  const i18n = useI18n();
  const { t, formatDateTime } = i18n;
  const exampleText = useExampleText();
  const recipeProblem = useRecipeProblemText();
  const selectId = useId();
  const [outcome, setOutcome] = useState<Outcome>({ status: 'idle' });
  const [replacing, setReplacing] = useState<{ readonly id: string; readonly recipe: Recipe } | null>(null);
  const [removing, setRemoving] = useState<SavedRecipe | null>(null);

  if (catalog.data === null) {
    return (
      <Card>
        <CardHeader title={t('imageEnhancement.composition.recipe.title')} subtitle={t('imageEnhancement.composition.recipe.subtitle')} />
        <CardBody>{catalog.status === 'error' ? <ErrorBlock error={catalog.error} onRetry={catalog.reload} /> : <LoadingIndicator />}</CardBody>
      </Card>
    );
  }
  const { examples, recipes, limits } = catalog.data;
  const origin = draft.origin;
  const selectedExample = origin.kind === 'example' ? examples.find((example) => example.id === origin.id) : undefined;
  const selectedSaved = origin.kind === 'saved' ? recipes.find((saved) => saved.id === origin.id) : undefined;
  const value = selectedExample !== undefined || selectedSaved !== undefined ? valueOf(origin) : 'custom';

  const choose = (next: string) => {
    setOutcome({ status: 'idle' });
    if (next === 'custom') {
      onChoose({ kind: 'custom' }, null);
      return;
    }
    const [kind, ...rest] = next.split(':');
    const id = rest.join(':');
    if (kind === 'example') {
      const found = examples.find((example) => example.id === id);
      if (found !== undefined) onChoose({ kind: 'example', id }, found.recipe);
    } else if (kind === 'saved') {
      const found = recipes.find((saved) => saved.id === id);
      if (found !== undefined) onChoose({ kind: 'saved', id }, found.recipe);
    }
  };

  const id = recipeIdFromName(draft.name, limits.maxIdChars);
  const taken = recipes.some((saved) => saved.id === id);
  let reason: string | null = null;
  if (draft.name.trim() === '') reason = t('imageEnhancement.composition.recipe.reasonName');
  else if (id === '') reason = t('imageEnhancement.composition.recipe.reasonId');
  else if (examples.some((example) => example.id === id)) reason = t('imageEnhancement.composition.recipe.reasonExample', { id });
  else if (!taken && recipes.length >= limits.maxRecipes) reason = t('imageEnhancement.composition.recipe.reasonFull', { max: limits.maxRecipes });
  else if (editorReason !== null) reason = editorReason;
  else if (outcome.status === 'saving') reason = t('imageEnhancement.save.reasonSaving');

  const send = (target: string, body: Recipe, replace: boolean) => {
    setOutcome({ status: 'saving' });
    services.putRecipe(target, body, replace).then(
      (result) => {
        setOutcome({ status: 'saved', id: result.recipe.id, created: result.created });
        onChoose({ kind: 'saved', id: result.recipe.id }, null);
        onChanged();
      },
      (error: unknown) => {
        if (isApiClientError(error) && error.code === 'image.recipe_exists' && !replace) {
          setOutcome({ status: 'idle' });
          setReplacing({ id: target, recipe: body });
          return;
        }
        if (isApiClientError(error) && error.code === 'image.invalid_recipe') onRefused(error);
        setOutcome({ status: 'error', error });
      },
    );
  };

  const remove = () => {
    const target = removing;
    if (target === null) return;
    setRemoving(null);
    services.deleteRecipe(target.id).then(
      () => {
        setOutcome({ status: 'deleted', name: target.name });
        if (origin.kind === 'saved' && origin.id === target.id) onChoose({ kind: 'custom' }, null);
        onChanged();
      },
      (error: unknown) => {
        setOutcome({ status: 'error', error });
        // A recipe that is already gone changes the list too.
        if (isApiClientError(error) && error.code === 'image.recipe_not_found') onChanged();
      },
    );
  };

  const failure = outcome.status === 'error' ? outcome.error : null;
  const invalid = isApiClientError(failure) && failure.code === 'image.invalid_recipe';
  const exampleTaken = isApiClientError(failure) && failure.code === 'image.recipe_exists';
  const nameProblem = problems.general.find((problem) => problem.field === 'name');
  const descriptionProblem = problems.general.find((problem) => problem.field === 'description');
  const otherProblems = problems.general.filter((problem) => problem.field !== 'name' && problem.field !== 'description');

  return (
    <Card>
      <CardHeader title={t('imageEnhancement.composition.recipe.title')} subtitle={t('imageEnhancement.composition.recipe.subtitle')} />
      <CardBody>
        <div className="composition-recipe">
          <Field label={t('imageEnhancement.composition.recipe.choose')}>
            {(control) => (
              <Select
                id={control.id}
                aria-describedby={control['aria-describedby']}
                value={value}
                onChange={(event) => {
                  choose(event.target.value);
                }}
              >
                <option value="custom">{t('imageEnhancement.composition.recipe.custom')}</option>
                <optgroup label={t('imageEnhancement.composition.recipe.examples')}>
                  {examples.map((example) => (
                    <option key={example.id} value={`example:${example.id}`}>
                      {exampleText(example).title}
                    </option>
                  ))}
                </optgroup>
                {recipes.length > 0 && (
                  <optgroup label={t('imageEnhancement.composition.recipe.saved')}>
                    {recipes.map((saved) => (
                      <option key={saved.id} value={`saved:${saved.id}`}>
                        {saved.name}
                      </option>
                    ))}
                  </optgroup>
                )}
              </Select>
            )}
          </Field>
          {selectedExample !== undefined && (
            <Alert tone="info" title={t('imageEnhancement.composition.recipe.exampleTitle')}>
              <p>{exampleText(selectedExample).note}</p>
              <p>{t('imageEnhancement.composition.recipe.requires', { channels: selectedExample.requires.join(', ') })}</p>
              {selectedExample.credit != null && <p>{t('imageEnhancement.composition.recipe.credit', { credit: selectedExample.credit })}</p>}
            </Alert>
          )}
          {selectedSaved !== undefined && (
            <div className="composition-saved">
              <p className="enhance-note">
                {t('imageEnhancement.composition.recipe.savedOn', { time: formatDateTime(new Date(selectedSaved.updatedAt), 'utc'), id: selectedSaved.id })}
              </p>
              <Button
                size="small"
                variant="danger"
                aria-label={t('imageEnhancement.composition.recipe.deleteNamed', { name: selectedSaved.name })}
                onClick={() => {
                  setRemoving(selectedSaved);
                }}
              >
                <Icon icon={Trash2} />
                {t('imageEnhancement.composition.recipe.delete')}
              </Button>
            </div>
          )}
          <p className="enhance-note">{t('imageEnhancement.composition.recipe.channelsHelp')}</p>
          <Field
            label={t('imageEnhancement.composition.recipe.name')}
            help={t('imageEnhancement.composition.recipe.nameHelp', { max: limits.maxNameChars })}
            error={nameProblem === undefined ? undefined : recipeProblem(nameProblem)}
          >
            {(control) => (
              <Input
                id={control.id}
                aria-describedby={control['aria-describedby']}
                aria-invalid={control['aria-invalid']}
                maxLength={limits.maxNameChars}
                autoComplete="off"
                value={draft.name}
                onChange={(event) => {
                  setOutcome({ status: 'idle' });
                  onName(event.target.value);
                }}
              />
            )}
          </Field>
          <Field
            label={t('imageEnhancement.composition.recipe.description')}
            error={descriptionProblem === undefined ? undefined : recipeProblem(descriptionProblem)}
          >
            {(control) => (
              <Textarea
                id={control.id}
                aria-describedby={control['aria-describedby']}
                aria-invalid={control['aria-invalid']}
                rows={2}
                maxLength={limits.maxDescriptionChars}
                value={draft.description}
                onChange={(event) => {
                  setOutcome({ status: 'idle' });
                  onDescription(event.target.value);
                }}
              />
            )}
          </Field>
          {otherProblems.length > 0 && (
            <ul className="enhance-general-problems" role="alert">
              {otherProblems.map((problem) => (
                <li key={`${problem.field}:${problem.code}`}>{recipeProblem(problem)}</li>
              ))}
            </ul>
          )}
          {id !== '' && <p className="enhance-note">{t('imageEnhancement.composition.recipe.identifier', { id })}</p>}
          <div className="enhance-save">
            <Button
              variant="secondary"
              disabled={reason !== null}
              aria-describedby={reason === null ? undefined : `${selectId}-reason`}
              onClick={() => {
                send(id, recipe(), false);
              }}
            >
              <Icon icon={Save} />
              {t('imageEnhancement.composition.recipe.save')}
            </Button>
            {reason !== null && (
              <p id={`${selectId}-reason`} className="enhance-note">
                {reason}
              </p>
            )}
          </div>
          <p className="enhance-note">{t('imageEnhancement.composition.recipe.library', { count: recipes.length, max: limits.maxRecipes })}</p>
          {outcome.status === 'saved' && (
            <Alert tone="success">{t(outcome.created ? 'imageEnhancement.composition.recipe.created' : 'imageEnhancement.composition.recipe.replaced', { id: outcome.id })}</Alert>
          )}
          {outcome.status === 'deleted' && <Alert tone="success">{t('imageEnhancement.composition.recipe.deleted', { name: outcome.name })}</Alert>}
          {invalid && <Alert tone="attention">{t('imageEnhancement.composition.preview.invalidRecipe')}</Alert>}
          {exampleTaken && <Alert tone="error">{t('imageEnhancement.composition.recipe.takenByExample')}</Alert>}
          {failure !== null && !invalid && !exampleTaken && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
        </div>
        <ConfirmDialog
          open={replacing !== null}
          tone="neutral"
          title={t('imageEnhancement.composition.recipe.replaceTitle')}
          message={t('imageEnhancement.composition.recipe.replaceText', { id: replacing?.id ?? '' })}
          confirmLabel={t('imageEnhancement.composition.recipe.replace')}
          cancelLabel={t('common.cancel')}
          closeLabel={t('common.close')}
          onCancel={() => {
            setReplacing(null);
          }}
          onConfirm={() => {
            const pending = replacing;
            setReplacing(null);
            if (pending !== null) send(pending.id, pending.recipe, true);
          }}
        />
        <ConfirmDialog
          open={removing !== null}
          title={t('imageEnhancement.composition.recipe.confirmTitle')}
          message={t('imageEnhancement.composition.recipe.confirmText', { name: removing?.name ?? '' })}
          confirmLabel={t('common.delete')}
          cancelLabel={t('common.cancel')}
          closeLabel={t('common.close')}
          onCancel={() => {
            setRemoving(null);
          }}
          onConfirm={remove}
        />
      </CardBody>
    </Card>
  );
}
