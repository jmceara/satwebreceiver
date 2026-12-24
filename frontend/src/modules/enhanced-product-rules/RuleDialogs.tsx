// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { OVERLAY_COLOURS, RULE_KINDS, type BackfillCount, type BackfillState, type BuiltInRecipe, type OverlayColour, type RuleKind } from '../../api/enhancedProducts';
import type { BuiltinTable } from '../../api/imageTables';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { Textarea } from '../../components/Textarea';
import { useI18n } from '../../i18n/useI18n';
import { CUSTOM_STEPS, presetTables, REGIONS, RECIPE_TYPES, type RecipeType, type RuleForm } from './ruleModel';

/** A preview made on a recent image: the picture and the product it was made from, or why there is none. */
export type RulePreview =
  | { readonly url: string; readonly product: string | undefined; readonly error?: undefined }
  | { readonly url?: undefined; readonly product?: undefined; readonly error: string };

/** The picture of a preview, with a link to the image it was made from. */
export function PreviewFigure({ preview }: { readonly preview: RulePreview }) {
  const { t } = useI18n();
  if (preview.error !== undefined) return <Alert tone="error">{preview.error}</Alert>;
  return (
    <figure className="enhanced-preview">
      <img src={preview.url} alt={t('enhancedProducts.form.previewAlt')} />
      {preview.product !== undefined && (
        <figcaption>
          <Link to={`/image-viewer/${preview.product}`}>{t('enhancedProducts.form.previewOf')}</Link>
        </figcaption>
      )}
    </figure>
  );
}

/**
 * The rule editor of task 249 for a new rule (*New rule* and *Duplicate*, ADR-035): every field, the
 * preview of the unsaved rule on a recent image, and the save. A stored rule is edited in its
 * Settings section.
 */
export function NewRuleDialog({
  form,
  errors,
  busy,
  tables,
  compositions,
  composites,
  preview,
  onChange,
  onPreview,
  onCancel,
  onSave,
}: {
  readonly form: RuleForm | null;
  readonly errors: Readonly<Record<string, string>>;
  readonly busy: boolean;
  readonly tables: readonly BuiltinTable[];
  readonly compositions: readonly BuiltInRecipe[];
  readonly composites: readonly BuiltInRecipe[];
  readonly preview: RulePreview | null;
  readonly onChange: (change: Partial<RuleForm>) => void;
  readonly onPreview: () => void;
  readonly onCancel: () => void;
  readonly onSave: () => void;
}) {
  const { t } = useI18n();
  const presets = presetTables(tables);
  return (
    <Modal
      open={form !== null}
      title={t('enhancedProducts.form.newTitle')}
      closeLabel={t('common.close')}
      size="large"
      onClose={onCancel}
      footer={
        <>
          <Button variant="secondary" onClick={onPreview} disabled={busy}>
            {t('enhancedProducts.form.preview')}
          </Button>
          <Button variant="secondary" onClick={onCancel}>
            {t('common.cancel')}
          </Button>
          <Button onClick={onSave} disabled={busy}>
            {t('enhancedProducts.form.save')}
          </Button>
        </>
      }
    >
      {form !== null && (
        <>
          {errors['form'] !== undefined && <Alert tone="error">{errors['form']}</Alert>}
          <FormGrid>
            <Field label={t('enhancedProducts.form.id')} help={t('enhancedProducts.form.idHelp')} error={errors['id']} required>
              {(control) => <Input {...control} value={form.id} onChange={(event) => { onChange({ id: event.target.value }); }} />}
            </Field>
            <Field label={t('enhancedProducts.form.name')} error={errors['name']} required>
              {(control) => <Input {...control} value={form.name} onChange={(event) => { onChange({ name: event.target.value }); }} />}
            </Field>
            <Field label={t('enhancedProducts.form.kind')}>
              {(control) => (
                <Select {...control} value={form.kind} onChange={(event) => { onChange({ kind: event.target.value as RuleKind }); }}>
                  {RULE_KINDS.map((kind) => (
                    <option key={kind} value={kind}>
                      {t(`enhancedProducts.kind.${kind}`)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('enhancedProducts.form.recipeType')}>
              {(control) => (
                <Select
                  {...control}
                  value={form.recipeType}
                  onChange={(event) => {
                    const recipeType = event.target.value as RecipeType;
                    const first = recipeType === 'composition' ? compositions[0]?.id : composites[0]?.id;
                    onChange({ recipeType, example: recipeType === 'chain' ? '' : (first ?? '') });
                  }}
                >
                  {RECIPE_TYPES.map((type) => (
                    <option key={type} value={type}>
                      {t(`enhancedProducts.recipeType.${type}`)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            {form.recipeType === 'chain' ? (
              <>
                <Field label={t('enhancedProducts.form.preset')} help={t('enhancedProducts.form.presetHelp')}>
                  {(control) => (
                    <Select {...control} value={form.preset} onChange={(event) => { onChange({ preset: event.target.value }); }}>
                      {presets.map((table) => (
                        <option key={`${table.kind}:${table.id}`} value={`${table.kind}:${table.id}`}>
                          {table.title}
                        </option>
                      ))}
                      {form.preset !== CUSTOM_STEPS && !presets.some((table) => `${table.kind}:${table.id}` === form.preset) && (
                        <option value={form.preset}>{form.preset}</option>
                      )}
                      <option value={CUSTOM_STEPS}>{t('enhancedProducts.form.customSteps')}</option>
                    </Select>
                  )}
                </Field>
                {form.preset === CUSTOM_STEPS && (
                  <Field label={t('enhancedProducts.form.steps')} help={t('enhancedProducts.form.stepsHelp')} error={errors['steps']} wide>
                    {(control) => <Textarea {...control} rows={6} value={form.steps} onChange={(event) => { onChange({ steps: event.target.value }); }} />}
                  </Field>
                )}
                <Field label={t('enhancedProducts.form.channels')} help={t('enhancedProducts.form.channelsHelp')}>
                  {(control) => <Input {...control} value={form.channels} onChange={(event) => { onChange({ channels: event.target.value }); }} />}
                </Field>
                <Field label={t('enhancedProducts.form.products')} help={t('enhancedProducts.form.productsHelp')}>
                  {(control) => <Input {...control} value={form.products} onChange={(event) => { onChange({ products: event.target.value }); }} />}
                </Field>
              </>
            ) : (
              <>
                <Field label={t('enhancedProducts.form.example')} error={errors['example']}>
                  {(control) => (
                    <Select {...control} value={form.example} onChange={(event) => { onChange({ example: event.target.value }); }}>
                      {(form.recipeType === 'composition' ? compositions : composites).map((recipe) => (
                        <option key={recipe.id} value={recipe.id}>
                          {recipe.title} ({recipe.requires.join(', ')})
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
                <Field label={t('enhancedProducts.form.wait')} help={t('enhancedProducts.form.waitHelp')} error={errors['waitMinutes']}>
                  {(control) => <Input {...control} inputMode="numeric" value={form.waitMinutes} onChange={(event) => { onChange({ waitMinutes: event.target.value }); }} />}
                </Field>
                {form.recipeType === 'composition' && (
                  <Field label={t('enhancedProducts.form.neighbour')} help={t('enhancedProducts.form.neighbourHelp')} error={errors['neighbourMinutes']}>
                    {(control) => <Input {...control} inputMode="numeric" value={form.neighbourMinutes} onChange={(event) => { onChange({ neighbourMinutes: event.target.value }); }} />}
                  </Field>
                )}
              </>
            )}
            <Field label={t('enhancedProducts.form.animationFrames')} help={t('enhancedProducts.form.animationFramesHelp')} error={errors['animationFrames']}>
              {(control) => <Input {...control} inputMode="numeric" value={form.animationFrames} onChange={(event) => { onChange({ animationFrames: event.target.value }); }} />}
            </Field>
            {Number(form.animationFrames) > 1 && (
              <Field label={t('enhancedProducts.form.animationFrameMs')} help={t('enhancedProducts.form.animationFrameMsHelp')} error={errors['animationFrameMs']}>
                {(control) => <Input {...control} inputMode="numeric" value={form.animationFrameMs} onChange={(event) => { onChange({ animationFrameMs: event.target.value }); }} />}
              </Field>
            )}
            <Field label={t('enhancedProducts.form.satellites')} help={t('enhancedProducts.form.satellitesHelp')}>
              {(control) => <Input {...control} value={form.satellites} onChange={(event) => { onChange({ satellites: event.target.value }); }} />}
            </Field>
            <Field label={t('enhancedProducts.form.regions')} help={t('enhancedProducts.form.regionsHelp')} group>
              {() => (
                <div className="checkbox-row">
                  {REGIONS.map((region) => (
                    <label key={region} className="checkbox">
                      <input
                        type="checkbox"
                        checked={form.regions.includes(region)}
                        onChange={(event) => {
                          onChange({ regions: event.target.checked ? [...form.regions, region] : form.regions.filter((r) => r !== region) });
                        }}
                      />{' '}
                      {region}
                    </label>
                  ))}
                </div>
              )}
            </Field>
            <Field label={t('enhancedProducts.form.overlay')} help={t('enhancedProducts.form.overlayHelp')} group>
              {() => (
                <div className="checkbox-row">
                  {(['borders', 'states', 'grid'] as const).map((layer) => (
                    <label key={layer} className="checkbox">
                      <input
                        type="checkbox"
                        checked={form[layer]}
                        onChange={(event) => {
                          onChange({ [layer]: event.target.checked });
                        }}
                      />{' '}
                      {t(`enhancedProducts.layer.${layer}`)}
                    </label>
                  ))}
                </div>
              )}
            </Field>
            <Field label={t('enhancedProducts.form.colour')}>
              {(control) => (
                <Select {...control} value={form.colour} onChange={(event) => { onChange({ colour: event.target.value as OverlayColour }); }}>
                  {OVERLAY_COLOURS.map((colour) => (
                    <option key={colour} value={colour}>
                      {t(`enhancedProducts.colour.${colour}`)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('enhancedProducts.form.options')} group>
              {() => (
                <>
                  <Switch label={t('enhancedProducts.form.legend')} help={t('enhancedProducts.form.legendHelp')} checked={form.legend} onChange={(event) => { onChange({ legend: event.target.checked }); }} />
                  <Switch label={t('enhancedProducts.form.enabled')} checked={form.enabled} onChange={(event) => { onChange({ enabled: event.target.checked }); }} />
                </>
              )}
            </Field>
          </FormGrid>
          {preview !== null && <PreviewFigure preview={preview} />}
        </>
      )}
    </Modal>
  );
}

/** The time range of a back-fill, as `datetime-local` values read as UTC. */
export interface BackfillRange {
  readonly rule: { readonly id: string; readonly name: string };
  readonly from: string;
  readonly to: string;
}

/** The back-fill dialog of task 249: a range, the count of the images in it, then the start. */
export function BackfillDialog({
  range,
  counted,
  error,
  busy,
  maxDays,
  onChange,
  onCount,
  onCancel,
  onStart,
}: {
  readonly range: BackfillRange | null;
  readonly counted: BackfillCount | null;
  readonly error: string | null;
  readonly busy: boolean;
  readonly maxDays: number;
  readonly onChange: (range: BackfillRange) => void;
  readonly onCount: () => void;
  readonly onCancel: () => void;
  readonly onStart: () => void;
}) {
  const { t, formatNumber } = useI18n();
  return (
    <Modal
      open={range !== null}
      title={t('enhancedProducts.backfill.title', { name: range?.rule.name ?? '' })}
      closeLabel={t('common.close')}
      onClose={onCancel}
      footer={
        <>
          <Button variant="secondary" onClick={onCount}>
            {t('enhancedProducts.backfill.count')}
          </Button>
          <Button variant="secondary" onClick={onCancel}>
            {t('common.cancel')}
          </Button>
          <Button onClick={onStart} disabled={busy || counted === null || counted.count === 0}>
            {t('enhancedProducts.backfill.start')}
          </Button>
        </>
      }
    >
      {range !== null && (
        <>
          <p>{t('enhancedProducts.backfill.intro', { days: formatNumber(maxDays) })}</p>
          <FormGrid>
            <Field label={t('enhancedProducts.backfill.from')}>
              {(control) => <Input {...control} type="datetime-local" value={range.from} onChange={(event) => { onChange({ ...range, from: event.target.value }); }} />}
            </Field>
            <Field label={t('enhancedProducts.backfill.to')}>
              {(control) => <Input {...control} type="datetime-local" value={range.to} onChange={(event) => { onChange({ ...range, to: event.target.value }); }} />}
            </Field>
          </FormGrid>
          {error !== null && <Alert tone="error">{error}</Alert>}
          {counted !== null && (
            <p role="status" data-testid="enhanced-products-count">
              {t(counted.truncated ? 'enhancedProducts.backfill.countedMore' : 'enhancedProducts.backfill.counted', { count: formatNumber(counted.count) })}
            </p>
          )}
        </>
      )}
    </Modal>
  );
}

/** The progress of the back-fill of the station (one at a time), with its *Cancel* when offered. */
export function BackfillProgress({ backfill, onCancel }: { readonly backfill: BackfillState; readonly onCancel?: (() => void) | undefined }) {
  const { t, formatNumber } = useI18n();
  return (
    <div className="enhanced-backfill" data-testid="enhanced-products-backfill">
      <p role="status">
        {t(backfill.running ? 'enhancedProducts.backfill.running' : backfill.cancelled ? 'enhancedProducts.backfill.cancelled' : 'enhancedProducts.backfill.ended', {
          rule: backfill.rule,
          processed: formatNumber(backfill.processed),
          total: formatNumber(backfill.total),
          made: formatNumber(backfill.made),
          skipped: formatNumber(backfill.skipped),
          failed: formatNumber(backfill.failed),
        })}
      </p>
      {backfill.running && <progress max={Math.max(1, backfill.total)} value={backfill.processed} aria-label={t('enhancedProducts.backfill.progress')} />}
      {backfill.running && onCancel !== undefined && (
        <Button variant="secondary" size="small" onClick={onCancel}>
          {t('enhancedProducts.backfill.cancel')}
        </Button>
      )}
    </div>
  );
}
