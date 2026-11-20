// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';
import { Link } from 'react-router';

import { api as applicationApi } from '../../api';
import {
  OVERLAY_COLOURS,
  RULE_KINDS,
  definitionOf,
  enhancedProductsApi,
  type BackfillCount,
  type EnhancedProductsApi,
  type EnhancedProductsState,
  type OverlayColour,
  type RuleDefinition,
  type RuleKind,
  type RuleView,
} from '../../api/enhancedProducts';
import { isApiClientError } from '../../api/errors';
import { fetchImageTables, type BuiltinTable } from '../../api/imageTables';
import { useRequest } from '../../api/useRequest';
import { Can, useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { Textarea } from '../../components/Textarea';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { useInterfaceMode } from '../../shared/interfaceMode';
import { ENHANCEMENT_PATH } from '../image-enhancement/address';

/** One instance for the application: a new one at each render would reload the panel forever. */
const APPLICATION_PRODUCTS = enhancedProductsApi(applicationApi);
const APPLICATION_TABLES = (signal: AbortSignal) => fetchImageTables(applicationApi, { signal });

const IDENTIFIER = /^[a-z0-9][a-z0-9-]{0,63}$/;
/** How often the panel reads the state again while a back-fill runs, in milliseconds. */
export const BACKFILL_REFRESH_MS = 3_000;
const REGIONS = ['FD', 'M1', 'M2'] as const;
/** The value of the colour table select that opens the steps as JSON. */
const CUSTOM_STEPS = '__custom__';

interface FormState {
  readonly id: string;
  readonly name: string;
  readonly kind: RuleKind;
  readonly enabled: boolean;
  readonly satellites: string;
  readonly regions: readonly string[];
  readonly channels: string;
  readonly products: string;
  readonly recipeType: 'chain' | 'composition' | 'composite';
  /** The colour table of a one-step chain, or `CUSTOM_STEPS`. */
  readonly preset: string;
  readonly steps: string;
  readonly example: string;
  readonly borders: boolean;
  readonly states: boolean;
  readonly grid: boolean;
  readonly colour: OverlayColour;
  readonly legend: boolean;
  readonly waitMinutes: string;
}

const list = (text: string): string[] =>
  text
    .split(',')
    .map((part) => part.trim())
    .filter((part) => part !== '');

/** The colour table a chain names when it is one gradient or colour map step, else `CUSTOM_STEPS`. */
function presetOf(rule: RuleDefinition): string {
  if (rule.recipe.type !== 'chain' || rule.recipe.steps.length !== 1) return CUSTOM_STEPS;
  const [step] = rule.recipe.steps;
  const preset = step?.parameters?.['preset'];
  return (step?.id === 'gradient' || step?.id === 'colormap') && typeof preset === 'string' && Object.keys(step.parameters ?? {}).length === 1
    ? `${step.id}:${preset}`
    : CUSTOM_STEPS;
}

function formOf(id: string, rule: RuleDefinition): FormState {
  return {
    id,
    name: rule.name,
    kind: rule.kind,
    enabled: rule.enabled,
    satellites: rule.satellites.join(', '),
    regions: rule.regions,
    channels: rule.channels.join(', '),
    products: rule.products.join(', '),
    recipeType: rule.recipe.type,
    preset: presetOf(rule),
    steps: rule.recipe.type === 'chain' ? JSON.stringify(rule.recipe.steps, null, 2) : '[]',
    example: rule.recipe.type === 'chain' ? '' : rule.recipe.example,
    borders: rule.overlay?.borders ?? false,
    states: rule.overlay?.states ?? false,
    grid: rule.overlay?.grid ?? false,
    colour: rule.overlay?.colour ?? 'white',
    legend: rule.legend,
    waitMinutes: String(rule.waitMinutes),
  };
}

const NEW_RULE: RuleDefinition = {
  name: '',
  enabled: true,
  kind: 'enhanced',
  satellites: [],
  regions: ['FD', 'M1', 'M2'],
  channels: ['13'],
  products: [],
  recipe: { type: 'chain', steps: [{ id: 'gradient', parameters: { preset: 'goestools-ir' } }] },
  overlay: { borders: true, states: true, grid: false, colour: 'white' },
  legend: false,
  waitMinutes: 5,
};

type Built = { readonly ok: true; readonly rule: RuleDefinition } | { readonly ok: false; readonly errors: Record<string, string> };

/** The rule the form describes, or why it cannot be read. */
function buildRule(form: FormState, t: ReturnType<typeof useI18n>['t']): Built {
  const errors: Record<string, string> = {};
  if (!IDENTIFIER.test(form.id)) errors['id'] = t('enhancedProducts.form.idInvalid');
  if (form.name.trim() === '') errors['name'] = t('enhancedProducts.form.nameRequired');
  const wait = Number(form.waitMinutes.trim());
  if (!/^\d+$/.test(form.waitMinutes.trim()) || wait < 1 || wait > 60) errors['waitMinutes'] = t('enhancedProducts.form.waitInvalid');
  let recipe: RuleDefinition['recipe'] | null = null;
  if (form.recipeType === 'chain') {
    if (form.preset !== CUSTOM_STEPS) {
      const [operation = 'gradient', preset = ''] = form.preset.split(':');
      recipe = { type: 'chain', steps: [{ id: operation, parameters: { preset } }] };
    } else {
      try {
        const steps: unknown = JSON.parse(form.steps);
        if (Array.isArray(steps) && steps.length > 0) {
          recipe = { type: 'chain', steps: steps as { id: string }[] };
        } else {
          errors['steps'] = t('enhancedProducts.form.stepsInvalid');
        }
      } catch {
        errors['steps'] = t('enhancedProducts.form.stepsInvalid');
      }
    }
  } else if (form.example === '') {
    errors['example'] = t('enhancedProducts.form.exampleRequired');
  } else {
    recipe = { type: form.recipeType, example: form.example };
  }
  if (Object.keys(errors).length > 0 || recipe === null) return { ok: false, errors };
  const overlay = form.borders || form.states || form.grid ? { borders: form.borders, states: form.states, grid: form.grid, colour: form.colour } : null;
  return {
    ok: true,
    rule: {
      name: form.name.trim(),
      enabled: form.enabled,
      kind: form.kind,
      satellites: list(form.satellites).map((s) => s.toLowerCase()),
      regions: form.regions,
      channels: list(form.channels),
      products: list(form.products).map((p) => p.toUpperCase()),
      recipe,
      overlay,
      legend: form.legend,
      waitMinutes: wait,
    },
  };
}

/** A UTC moment of a `datetime-local` value read as UTC, as the API writes it. */
export function utcOf(local: string): string | null {
  return /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(local) ? `${local}:00Z` : null;
}

/**
 * The automatic enhanced products under Configuration → Images (task 249; it replaces the easy mode panel of task
 * 252): what the master switch does now, the counters of the runner, the progress of a back-fill, and the rules with
 * what each made and whether it can run, each one switched on or off. In the Advanced mode the rules are also edited,
 * added, duplicated, removed, reset to the defaults, previewed on a recent image and run over a time range
 * (back-fill). The master switch itself is the *Colour images like Goestools* field of the form above.
 */
export function EnhancedProductsPanel({
  api = APPLICATION_PRODUCTS,
  tables = APPLICATION_TABLES,
  onChanged,
}: {
  readonly api?: EnhancedProductsApi | undefined;
  readonly tables?: ((signal: AbortSignal) => Promise<{ readonly builtin: readonly BuiltinTable[] }>) | undefined;
  readonly onChanged?: (() => void) | undefined;
}) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const toasts = useToast();
  const { mode } = useInterfaceMode();
  const advanced = mode === 'advanced';
  const canProcess = useCan('images.process');
  const load = useCallback((signal: AbortSignal) => api.getState({ signal }), [api]);
  const state = useRequest(load);
  const tableList = useRequest(tables);
  const [editing, setEditing] = useState<{ readonly form: FormState; readonly isNew: boolean } | null>(null);
  const [formErrors, setFormErrors] = useState<Record<string, string>>({});
  const [removing, setRemoving] = useState<RuleView | null>(null);
  const [resetting, setResetting] = useState(false);
  const [busy, setBusy] = useState(false);
  const [preview, setPreview] = useState<{ readonly url: string; readonly product: string | undefined } | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [backfill, setBackfill] = useState<{ readonly rule: RuleView; readonly from: string; readonly to: string } | null>(null);
  const [counted, setCounted] = useState<BackfillCount | null>(null);
  const [backfillError, setBackfillError] = useState<string | null>(null);

  const data: EnhancedProductsState | null = state.data;
  const running = data?.backfill?.running === true;
  const { reload } = state;
  useEffect(() => {
    if (!running) return undefined;
    const timer = window.setInterval(reload, BACKFILL_REFRESH_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [running, reload]);
  useEffect(
    () => () => {
      if (preview !== null) URL.revokeObjectURL(preview.url);
    },
    [preview],
  );

  const changed = () => {
    state.reload();
    onChanged?.();
  };
  const fail = (error: unknown) => {
    toasts.notify({ role: 'error', message: isApiClientError(error) ? error.message : t('enhancedProducts.failed') });
  };

  const toggle = async (rule: RuleView) => {
    setBusy(true);
    try {
      await api.saveRule(rule.id, { ...definitionOf(rule), enabled: !rule.enabled });
      changed();
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
    }
  };

  const setForm = (change: Partial<FormState>) => {
    setEditing((current) => (current === null ? null : { ...current, form: { ...current.form, ...change } }));
  };
  const openEditor = (form: FormState, isNew: boolean) => {
    setFormErrors({});
    setPreview(null);
    setPreviewError(null);
    setEditing({ form, isNew });
  };

  const save = async () => {
    if (editing === null) return;
    const built = buildRule(editing.form, t);
    if (!built.ok) {
      setFormErrors(built.errors);
      return;
    }
    setBusy(true);
    try {
      await api.saveRule(editing.form.id, built.rule);
      toasts.notify({ role: 'success', message: t('enhancedProducts.saved') });
      setEditing(null);
      changed();
    } catch (error) {
      if (isApiClientError(error) && error.fields.length > 0) {
        setFormErrors({ form: error.fields.map((field) => `${field.field}: ${field.message}`).join(' ') });
      } else {
        setFormErrors({ form: isApiClientError(error) ? error.message : t('enhancedProducts.failed') });
      }
    } finally {
      setBusy(false);
    }
  };

  const runPreview = async () => {
    if (editing === null) return;
    const built = buildRule(editing.form, t);
    if (!built.ok) {
      setFormErrors(built.errors);
      return;
    }
    setPreviewError(null);
    const result = await api.preview(built.rule, 512, new AbortController().signal);
    if (result.ok) {
      setPreview({ url: URL.createObjectURL(result.blob), product: result.meta.productId });
    } else {
      setPreview(null);
      setPreviewError(result.error.message);
    }
  };

  const remove = async () => {
    if (removing === null) return;
    const rule = removing;
    setRemoving(null);
    try {
      await api.removeRule(rule.id);
      toasts.notify({ role: 'success', message: t('enhancedProducts.removed') });
      changed();
    } catch (error) {
      fail(error);
    }
  };

  const reset = async () => {
    setResetting(false);
    try {
      await api.reset();
      toasts.notify({ role: 'success', message: t('enhancedProducts.resetDone') });
      changed();
    } catch (error) {
      fail(error);
    }
  };

  const countBackfill = async () => {
    if (backfill === null) return;
    const from = utcOf(backfill.from);
    const to = utcOf(backfill.to);
    setCounted(null);
    if (from === null || to === null) {
      setBackfillError(t('enhancedProducts.backfill.rangeInvalid'));
      return;
    }
    setBackfillError(null);
    try {
      setCounted(await api.countBackfill(backfill.rule.id, from, to));
    } catch (error) {
      setBackfillError(isApiClientError(error) ? error.message : t('enhancedProducts.failed'));
    }
  };

  const startBackfill = async () => {
    if (backfill === null) return;
    const from = utcOf(backfill.from);
    const to = utcOf(backfill.to);
    if (from === null || to === null) return;
    setBusy(true);
    try {
      await api.startBackfill(backfill.rule.id, from, to);
      toasts.notify({ role: 'success', message: t('enhancedProducts.backfill.started') });
      setBackfill(null);
      state.reload();
    } catch (error) {
      setBackfillError(isApiClientError(error) ? error.message : t('enhancedProducts.failed'));
    } finally {
      setBusy(false);
    }
  };

  const cancelBackfill = async () => {
    try {
      await api.cancelBackfill();
      state.reload();
    } catch (error) {
      fail(error);
    }
  };

  const recipeText = (rule: RuleView): string => {
    if (rule.recipe.type === 'chain') {
      return rule.recipe.steps
        .map((step) => {
          const preset = step.parameters?.['preset'];
          return typeof preset === 'string' ? `${step.id} ${preset}` : step.id;
        })
        .join(' → ');
    }
    const example = rule.recipe.example;
    const known = [...(data?.compositions ?? []), ...(data?.composites ?? [])].find((recipe) => recipe.id === example);
    return known?.title ?? example;
  };
  const selectsText = (rule: RuleView): string =>
    [
      rule.satellites.length > 0 ? rule.satellites.join(', ') : t('enhancedProducts.anySatellite'),
      rule.regions.length > 0 ? rule.regions.join(', ') : t('enhancedProducts.anyRegion'),
      rule.recipe.type !== 'chain'
        ? t('enhancedProducts.needs', { channels: rule.needs.join(', ') })
        : rule.products.length > 0
          ? t('enhancedProducts.products', { products: rule.products.join(', ') })
          : rule.channels.length > 0
            ? t('enhancedProducts.channels', { channels: rule.channels.join(', ') })
            : t('enhancedProducts.anyChannel'),
    ].join(' · ');

  const presets = (tableList.data?.builtin ?? []).filter((table) => table.kind === 'gradient' || table.kind === 'colormap');
  const form = editing?.form;

  return (
    <section className="enhanced-products" aria-labelledby="enhanced-products-title">
      <h3 id="enhanced-products-title">{t('enhancedProducts.title')}</h3>
      <p>{t('enhancedProducts.intro')}</p>
      {state.status === 'error' && data === null && (
        <Alert tone="error" title={t('enhancedProducts.unavailable')}>
          {isApiClientError(state.error) ? state.error.message : t('enhancedProducts.failed')}
        </Alert>
      )}
      {data === null && state.status !== 'error' && <LoadingIndicator />}
      {data !== null && (
        <>
          <p role="status" data-testid="enhanced-products-state">
            <Badge tone={data.enabled ? 'success' : undefined}>{data.enabled ? t('enhancedProducts.badgeOn') : t('enhancedProducts.badgeOff')}</Badge>{' '}
            {data.enabled
              ? t('enhancedProducts.on', { count: formatNumber(data.rules.filter((rule) => rule.enabled && rule.problem === null).length) })
              : t('enhancedProducts.off')}
          </p>
          <Alert tone="info">{t('enhancedProducts.notMeasurement')}</Alert>
          <p className="field-help">{t('enhancedProducts.format')}</p>
          <p className="field-help">{t('enhancedProducts.credit')}</p>

          <h4>{t('enhancedProducts.counters')}</h4>
          {data.counters === null ? (
            <p className="field-help">{t('enhancedProducts.notRunning')}</p>
          ) : (
            <dl className="key-values" data-testid="enhanced-products-counters">
              {(['done', 'skipped', 'waiting', 'givenUp', 'failed', 'dropped'] as const).map((key) => (
                <div key={key}>
                  <dt>{t(`enhancedProducts.counter.${key}`)}</dt>
                  <dd>{formatNumber(data.counters?.[key] ?? 0)}</dd>
                </div>
              ))}
            </dl>
          )}

          {data.backfill !== null && (
            <div className="enhanced-backfill" data-testid="enhanced-products-backfill">
              <p role="status">
                {t(data.backfill.running ? 'enhancedProducts.backfill.running' : data.backfill.cancelled ? 'enhancedProducts.backfill.cancelled' : 'enhancedProducts.backfill.ended', {
                  rule: data.backfill.rule,
                  processed: formatNumber(data.backfill.processed),
                  total: formatNumber(data.backfill.total),
                  made: formatNumber(data.backfill.made),
                  skipped: formatNumber(data.backfill.skipped),
                  failed: formatNumber(data.backfill.failed),
                })}
              </p>
              {data.backfill.running && (
                <progress max={Math.max(1, data.backfill.total)} value={data.backfill.processed} aria-label={t('enhancedProducts.backfill.progress')} />
              )}
              {data.backfill.running && advanced && canProcess && (
                <Button variant="secondary" size="small" onClick={() => void cancelBackfill()}>
                  {t('enhancedProducts.backfill.cancel')}
                </Button>
              )}
            </div>
          )}

          <h4>{t('enhancedProducts.rules')}</h4>
          {data.rules.length === 0 ? (
            <p className="sdr-unavailable">{t('enhancedProducts.none')}</p>
          ) : (
            <div className="playback-scroll">
              <table className="playback-table" data-testid="enhanced-products-rules">
                <caption className="visually-hidden">{t('enhancedProducts.rules')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('enhancedProducts.column.rule')}</th>
                    <th scope="col">{t('enhancedProducts.column.makes')}</th>
                    <th scope="col">{t('enhancedProducts.column.selects')}</th>
                    <th scope="col">{t('enhancedProducts.column.state')}</th>
                    <th scope="col">{t('enhancedProducts.column.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {data.rules.map((rule) => (
                    <tr key={rule.id} data-rule={rule.id}>
                      <th scope="row">
                        {rule.name}
                        <br />
                        <span className="field-help">{rule.id}</span>
                      </th>
                      <td>
                        {t(`enhancedProducts.kind.${rule.kind}`)}
                        <br />
                        <span className="field-help">{recipeText(rule)}</span>
                      </td>
                      <td>{selectsText(rule)}</td>
                      <td>
                        {rule.problem !== null ? (
                          <Badge tone="error">{t('enhancedProducts.cannotRun')}</Badge>
                        ) : (
                          <Badge tone={rule.enabled ? 'success' : undefined}>{rule.enabled ? t('enhancedProducts.ruleOn') : t('enhancedProducts.ruleOff')}</Badge>
                        )}
                        {rule.problem !== null && (
                          <p className="field-error">
                            {rule.problem.field}: {rule.problem.reason}
                          </p>
                        )}
                        {rule.status !== null && (
                          <p className="field-help">
                            {t('enhancedProducts.ruleCounts', {
                              done: formatNumber(rule.status.done),
                              failed: formatNumber(rule.status.failed),
                              givenUp: formatNumber(rule.status.givenUp),
                            })}
                            {rule.status.lastMade !== null &&
                              ` ${t('enhancedProducts.lastMade', { time: formatDateTime(new Date(rule.status.lastMade), 'utc') })}`}
                          </p>
                        )}
                        {rule.status?.lastError != null && <p className="field-help">{t('enhancedProducts.lastError', { reason: rule.status.lastError })}</p>}
                      </td>
                      <td>
                        <div className="playback-actions">
                          <Can permission="images.process">
                          <Switch
                            label={t('enhancedProducts.enable', { name: rule.name })}
                            checked={rule.enabled}
                            disabled={busy}
                            onChange={() => void toggle(rule)}
                          />
                          </Can>
                          {advanced && canProcess && (
                            <>
                              <Button size="small" variant="secondary" onClick={() => { openEditor(formOf(rule.id, definitionOf(rule)), false); }}>
                                {t('enhancedProducts.edit')}
                              </Button>
                              <Button
                                size="small"
                                variant="secondary"
                                onClick={() => {
                                  openEditor({ ...formOf(`${rule.id}-copy`.slice(0, 64), definitionOf(rule)), name: t('enhancedProducts.copyName', { name: rule.name }) }, true);
                                }}
                              >
                                {t('enhancedProducts.duplicate')}
                              </Button>
                              <Button
                                size="small"
                                variant="secondary"
                                disabled={running || rule.problem !== null}
                                onClick={() => {
                                  const now = new Date();
                                  const day = new Date(now.getTime() - 24 * 3_600_000);
                                  setCounted(null);
                                  setBackfillError(null);
                                  setBackfill({ rule, from: day.toISOString().slice(0, 16), to: now.toISOString().slice(0, 16) });
                                }}
                              >
                                {t('enhancedProducts.backfill.open')}
                              </Button>
                              <Button size="small" variant="danger" onClick={() => { setRemoving(rule); }}>
                                {t('enhancedProducts.remove')}
                              </Button>
                            </>
                          )}
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          {advanced && canProcess ? (
            <div className="playback-actions">
              <Button
                disabled={data.rules.length >= data.maxRules}
                onClick={() => {
                  openEditor(formOf('', NEW_RULE), true);
                }}
              >
                {t('enhancedProducts.add')}
              </Button>
              <Button variant="secondary" onClick={() => { setResetting(true); }}>
                {t('enhancedProducts.reset')}
              </Button>
            </div>
          ) : advanced ? null : (
            <p className="field-help">{t('enhancedProducts.advancedHint')}</p>
          )}
          <p>
            <Link to={ENHANCEMENT_PATH}>{t('enhancedProducts.manual')}</Link>
          </p>
        </>
      )}

      <Modal
        open={editing !== null}
        title={editing?.isNew === true ? t('enhancedProducts.form.newTitle') : t('enhancedProducts.form.editTitle')}
        closeLabel={t('common.close')}
        size="large"
        onClose={() => { setEditing(null); }}
        footer={
          <>
            <Button variant="secondary" onClick={() => void runPreview()} disabled={busy}>
              {t('enhancedProducts.form.preview')}
            </Button>
            <Button variant="secondary" onClick={() => { setEditing(null); }}>
              {t('common.cancel')}
            </Button>
            <Button onClick={() => void save()} disabled={busy}>
              {t('enhancedProducts.form.save')}
            </Button>
          </>
        }
      >
        {form !== undefined && (
          <>
            {formErrors['form'] !== undefined && <Alert tone="error">{formErrors['form']}</Alert>}
            <FormGrid>
              <Field label={t('enhancedProducts.form.id')} help={t('enhancedProducts.form.idHelp')} error={formErrors['id']} required>
                {(control) => <Input {...control} value={form.id} disabled={editing?.isNew !== true} onChange={(event) => { setForm({ id: event.target.value }); }} />}
              </Field>
              <Field label={t('enhancedProducts.form.name')} error={formErrors['name']} required>
                {(control) => <Input {...control} value={form.name} onChange={(event) => { setForm({ name: event.target.value }); }} />}
              </Field>
              <Field label={t('enhancedProducts.form.kind')}>
                {(control) => (
                  <Select {...control} value={form.kind} onChange={(event) => { setForm({ kind: event.target.value as RuleKind }); }}>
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
                      const recipeType = event.target.value as FormState['recipeType'];
                      const first = recipeType === 'composition' ? data?.compositions[0]?.id : data?.composites[0]?.id;
                      setForm({ recipeType, example: recipeType === 'chain' ? '' : (first ?? '') });
                    }}
                  >
                    {(['chain', 'composition', 'composite'] as const).map((type) => (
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
                      <Select {...control} value={form.preset} onChange={(event) => { setForm({ preset: event.target.value }); }}>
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
                    <Field label={t('enhancedProducts.form.steps')} help={t('enhancedProducts.form.stepsHelp')} error={formErrors['steps']} wide>
                      {(control) => <Textarea {...control} rows={6} value={form.steps} onChange={(event) => { setForm({ steps: event.target.value }); }} />}
                    </Field>
                  )}
                  <Field label={t('enhancedProducts.form.channels')} help={t('enhancedProducts.form.channelsHelp')}>
                    {(control) => <Input {...control} value={form.channels} onChange={(event) => { setForm({ channels: event.target.value }); }} />}
                  </Field>
                  <Field label={t('enhancedProducts.form.products')} help={t('enhancedProducts.form.productsHelp')}>
                    {(control) => <Input {...control} value={form.products} onChange={(event) => { setForm({ products: event.target.value }); }} />}
                  </Field>
                </>
              ) : (
                <>
                  <Field label={t('enhancedProducts.form.example')} error={formErrors['example']}>
                    {(control) => (
                      <Select {...control} value={form.example} onChange={(event) => { setForm({ example: event.target.value }); }}>
                        {(form.recipeType === 'composition' ? (data?.compositions ?? []) : (data?.composites ?? [])).map((recipe) => (
                          <option key={recipe.id} value={recipe.id}>
                            {recipe.title} ({recipe.requires.join(', ')})
                          </option>
                        ))}
                      </Select>
                    )}
                  </Field>
                  <Field label={t('enhancedProducts.form.wait')} help={t('enhancedProducts.form.waitHelp')} error={formErrors['waitMinutes']}>
                    {(control) => <Input {...control} inputMode="numeric" value={form.waitMinutes} onChange={(event) => { setForm({ waitMinutes: event.target.value }); }} />}
                  </Field>
                </>
              )}
              <Field label={t('enhancedProducts.form.satellites')} help={t('enhancedProducts.form.satellitesHelp')}>
                {(control) => <Input {...control} value={form.satellites} onChange={(event) => { setForm({ satellites: event.target.value }); }} />}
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
                            setForm({ regions: event.target.checked ? [...form.regions, region] : form.regions.filter((r) => r !== region) });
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
                            setForm({ [layer]: event.target.checked });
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
                  <Select {...control} value={form.colour} onChange={(event) => { setForm({ colour: event.target.value as OverlayColour }); }}>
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
                    <Switch label={t('enhancedProducts.form.legend')} help={t('enhancedProducts.form.legendHelp')} checked={form.legend} onChange={(event) => { setForm({ legend: event.target.checked }); }} />
                    <Switch label={t('enhancedProducts.form.enabled')} checked={form.enabled} onChange={(event) => { setForm({ enabled: event.target.checked }); }} />
                  </>
                )}
              </Field>
            </FormGrid>
            {previewError !== null && <Alert tone="error">{previewError}</Alert>}
            {preview !== null && (
              <figure className="enhanced-preview">
                <img src={preview.url} alt={t('enhancedProducts.form.previewAlt')} />
                {preview.product !== undefined && (
                  <figcaption>
                    <Link to={`/image-viewer/${preview.product}`}>{t('enhancedProducts.form.previewOf')}</Link>
                  </figcaption>
                )}
              </figure>
            )}
          </>
        )}
      </Modal>

      <Modal
        open={backfill !== null}
        title={t('enhancedProducts.backfill.title', { name: backfill?.rule.name ?? '' })}
        closeLabel={t('common.close')}
        onClose={() => { setBackfill(null); }}
        footer={
          <>
            <Button variant="secondary" onClick={() => void countBackfill()}>
              {t('enhancedProducts.backfill.count')}
            </Button>
            <Button variant="secondary" onClick={() => { setBackfill(null); }}>
              {t('common.cancel')}
            </Button>
            <Button onClick={() => void startBackfill()} disabled={busy || counted === null || counted.count === 0}>
              {t('enhancedProducts.backfill.start')}
            </Button>
          </>
        }
      >
        {backfill !== null && (
          <>
            <p>{t('enhancedProducts.backfill.intro', { days: formatNumber(data?.maxBackfillDays ?? 31) })}</p>
            <FormGrid>
              <Field label={t('enhancedProducts.backfill.from')}>
                {(control) => (
                  <Input
                    {...control}
                    type="datetime-local"
                    value={backfill.from}
                    onChange={(event) => {
                      setCounted(null);
                      setBackfill({ ...backfill, from: event.target.value });
                    }}
                  />
                )}
              </Field>
              <Field label={t('enhancedProducts.backfill.to')}>
                {(control) => (
                  <Input
                    {...control}
                    type="datetime-local"
                    value={backfill.to}
                    onChange={(event) => {
                      setCounted(null);
                      setBackfill({ ...backfill, to: event.target.value });
                    }}
                  />
                )}
              </Field>
            </FormGrid>
            {backfillError !== null && <Alert tone="error">{backfillError}</Alert>}
            {counted !== null && (
              <p role="status" data-testid="enhanced-products-count">
                {t(counted.truncated ? 'enhancedProducts.backfill.countedMore' : 'enhancedProducts.backfill.counted', { count: formatNumber(counted.count) })}
              </p>
            )}
          </>
        )}
      </Modal>

      <ConfirmDialog
        open={removing !== null}
        title={t('enhancedProducts.removeTitle')}
        message={t('enhancedProducts.removeText', { name: removing?.name ?? '' })}
        confirmLabel={t('enhancedProducts.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        tone="danger"
        onCancel={() => { setRemoving(null); }}
        onConfirm={() => void remove()}
      />
      <ConfirmDialog
        open={resetting}
        title={t('enhancedProducts.resetTitle')}
        message={t('enhancedProducts.resetText')}
        confirmLabel={t('enhancedProducts.reset')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => { setResetting(false); }}
        onConfirm={() => void reset()}
      />
    </section>
  );
}
