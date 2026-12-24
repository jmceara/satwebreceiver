// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';
import { Link, useNavigate } from 'react-router';

import { api as applicationApi } from '../../api';
import {
  definitionOf,
  enhancedProductsApi,
  type BackfillCount,
  type EnhancedProductsApi,
  type RuleDefinition,
  type RuleView,
} from '../../api/enhancedProducts';
import { isApiClientError } from '../../api/errors';
import { fetchImageTables, type BuiltinTable } from '../../api/imageTables';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import {
  CollectionScreen,
  collectionPath,
  type CollectionItem,
  type FactRow,
  type ItemAction,
  type ItemSection,
  type ItemState,
  type ScreenDescription,
} from '../../shared/collection';
import { useInterfaceMode } from '../../shared/interfaceMode';
import { refused, SAVED, type ItemSaveResult } from '../configuration/itemSave';
import { ENHANCEMENT_PATH } from '../image-enhancement/address';
import { BackfillDialog, BackfillProgress, NewRuleDialog, PreviewFigure, type BackfillRange, type RulePreview } from './RuleDialogs';
import {
  BACKFILL_REFRESH_MS,
  buildRule,
  formOf,
  formWithChanges,
  NEW_RULE,
  optionOfProblem,
  ruleSettingsGroups,
  utcOf,
  type RuleChoices,
  type RuleForm,
} from './ruleModel';

/** The module of the screen (`/enhanced-product-rules/<rule>/<section>`). */
export const RULES_MODULE = 'enhanced-product-rules';
/** The longest side of a preview, in pixels. */
export const PREVIEW_SIDE = 512;

/** One instance for the application: a new one at each render would reload the screen forever. */
const APPLICATION_PRODUCTS = enhancedProductsApi(applicationApi);
const APPLICATION_TABLES = (signal: AbortSignal) => fetchImageTables(applicationApi, { signal });

/**
 * The rules of the automatic enhanced products (task 249) as a collection screen (task 340,
 * ADR-038): each rule is an item with *Overview*, *Settings* and, in the Advanced mode, *Preview*.
 * Both modes switch a rule on or off; the Advanced mode also edits, previews, duplicates, removes and
 * back-fills a rule, adds one (*New rule*, the editor dialog) and resets the rules to the defaults.
 * The master switch and the counters of the runner stay in Configuration → Images. Changes need
 * `images.process`; the server decides.
 */
export function EnhancedProductRulesPage({
  api = APPLICATION_PRODUCTS,
  tables = APPLICATION_TABLES,
}: {
  readonly api?: EnhancedProductsApi | undefined;
  readonly tables?: ((signal: AbortSignal) => Promise<{ readonly builtin: readonly BuiltinTable[] }>) | undefined;
}) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const toasts = useToast();
  const navigate = useNavigate();
  const { mode } = useInterfaceMode();
  const advanced = mode === 'advanced';
  const canProcess = useCan('images.process');
  const load = useCallback((signal: AbortSignal) => api.getState({ signal }), [api]);
  const state = useRequest(load);
  const tableList = useRequest(tables);
  const [creating, setCreating] = useState<RuleForm | null>(null);
  const [formErrors, setFormErrors] = useState<Record<string, string>>({});
  const [draftPreview, setDraftPreview] = useState<RulePreview | null>(null);
  /** The preview of a stored rule, by rule. */
  const [previews, setPreviews] = useState<Readonly<Record<string, RulePreview>>>({});
  const [previewing, setPreviewing] = useState<string | null>(null);
  const [removing, setRemoving] = useState<RuleView | null>(null);
  const [resetting, setResetting] = useState(false);
  const [adding, setAdding] = useState(false);
  // The choice of the dialog of the action: also give the animation to the unedited built-in rules (task 400).
  const [alsoAnimate, setAlsoAnimate] = useState(true);
  const [busy, setBusy] = useState(false);
  const [backfill, setBackfill] = useState<BackfillRange | null>(null);
  const [counted, setCounted] = useState<BackfillCount | null>(null);
  const [backfillError, setBackfillError] = useState<string | null>(null);

  const data = state.data;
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
      if (draftPreview?.url !== undefined) URL.revokeObjectURL(draftPreview.url);
    },
    [draftPreview],
  );
  /** The pictures of the stored rules' previews, released when replaced and when the screen closes. */
  const previewUrls = useRef(new Set<string>());
  useEffect(() => {
    const urls = previewUrls.current;
    return () => {
      for (const url of urls) URL.revokeObjectURL(url);
      urls.clear();
    };
  }, []);

  const failure = (error: unknown) => (isApiClientError(error) ? error.message : t('enhancedProducts.failed'));
  const fail = (error: unknown) => {
    toasts.notify({ role: 'error', message: failure(error) });
  };
  const choices: RuleChoices = {
    tables: tableList.data?.builtin ?? [],
    compositions: data?.compositions ?? [],
    composites: data?.composites ?? [],
  };

  const toggle = async (rule: RuleView) => {
    setBusy(true);
    try {
      await api.saveRule(rule.id, { ...definitionOf(rule), enabled: !rule.enabled });
      reload();
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
    }
  };

  const previewOf = async (rule: RuleDefinition): Promise<RulePreview> => {
    const result = await api.preview(rule, PREVIEW_SIDE, new AbortController().signal);
    return result.ok ? { url: URL.createObjectURL(result.blob), product: result.meta.productId } : { error: result.error.message };
  };

  const previewStored = async (rule: RuleView) => {
    setPreviewing(rule.id);
    const replaced = previews[rule.id]?.url;
    if (replaced !== undefined) {
      URL.revokeObjectURL(replaced);
      previewUrls.current.delete(replaced);
    }
    try {
      const preview = await previewOf(definitionOf(rule));
      if (preview.url !== undefined) previewUrls.current.add(preview.url);
      setPreviews((current) => ({ ...current, [rule.id]: preview }));
    } catch (error) {
      setPreviews((current) => ({ ...current, [rule.id]: { error: failure(error) } }));
    } finally {
      setPreviewing(null);
    }
  };

  const previewDraft = async () => {
    if (creating === null) return;
    const built = buildRule(creating, t);
    if (!built.ok) {
      setFormErrors(built.errors);
      return;
    }
    setFormErrors({});
    try {
      setDraftPreview(await previewOf(built.rule));
    } catch (error) {
      setDraftPreview({ error: failure(error) });
    }
  };

  const openNew = (form: RuleForm) => {
    setFormErrors({});
    setDraftPreview(null);
    setCreating(form);
  };

  /** The problems of the server by option of the Settings section, and what belongs to no field. */
  const serverProblems = (error: unknown, form: RuleForm): { byOption: Record<string, string>; rest: string | null } => {
    const byOption: Record<string, string> = {};
    const rest: string[] = [];
    if (isApiClientError(error) && error.fields.length > 0) {
      for (const field of error.fields) {
        const option = optionOfProblem(field.field, form);
        if (option === null) rest.push(`${field.field}: ${field.message}`);
        else byOption[option] ??= field.message;
      }
      return { byOption, rest: rest.length > 0 ? rest.join(' ') : null };
    }
    return { byOption, rest: failure(error) };
  };

  /** The save of the Settings section: the rule alone, as the editor builds it. */
  const saveSettings = async (rule: RuleView, changes: Readonly<Record<string, unknown>>): Promise<ItemSaveResult> => {
    const form = formWithChanges(formOf(rule.id, definitionOf(rule)), changes, choices);
    const built = buildRule(form, t);
    if (!built.ok) {
      const details: Record<string, Record<string, string>> = {};
      for (const [name, message] of Object.entries(built.errors)) {
        const option = optionOfProblem(name, form) ?? name;
        details[option] = { '': message };
      }
      return { ok: false, cancelled: false, details, message: null };
    }
    setBusy(true);
    try {
      await api.saveRule(rule.id, built.rule);
      toasts.notify({ role: 'success', message: t('enhancedProducts.saved') });
      return SAVED;
    } catch (error) {
      const { byOption, rest } = serverProblems(error, form);
      if (Object.keys(byOption).length === 0) return refused(rest ?? t('enhancedProducts.failed'));
      return { ok: false, cancelled: false, details: Object.fromEntries(Object.entries(byOption).map(([option, text]) => [option, { '': text }])), message: rest };
    } finally {
      setBusy(false);
      reload();
    }
  };

  const create = async () => {
    if (creating === null) return;
    const form = creating;
    const built = buildRule(form, t);
    if (!built.ok) {
      setFormErrors(built.errors);
      return;
    }
    setFormErrors({});
    setBusy(true);
    try {
      await api.saveRule(form.id, built.rule);
      toasts.notify({ role: 'success', message: t('enhancedProducts.saved') });
      setCreating(null);
      reload();
      void navigate(collectionPath(RULES_MODULE, form.id));
    } catch (error) {
      if (isApiClientError(error) && error.fields.length > 0) {
        setFormErrors({ form: error.fields.map((field) => `${field.field}: ${field.message}`).join(' ') });
      } else {
        setFormErrors({ form: failure(error) });
      }
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (removing === null) return;
    const rule = removing;
    setRemoving(null);
    try {
      await api.removeRule(rule.id);
      toasts.notify({ role: 'success', message: t('enhancedProducts.removed') });
      reload();
      void navigate(collectionPath(RULES_MODULE));
    } catch (error) {
      fail(error);
    }
  };

  const reset = async () => {
    setResetting(false);
    try {
      await api.reset();
      toasts.notify({ role: 'success', message: t('enhancedProducts.resetDone') });
      reload();
    } catch (error) {
      fail(error);
    }
  };

  const addMissing = async () => {
    setAdding(false);
    try {
      const result = await api.addMissing(alsoAnimate && (data?.animationUpgradable.length ?? 0) > 0);
      const parts: string[] = [];
      if (result.added.length > 0) parts.push(t('enhancedProducts.addMissingDone', { names: result.added.map((rule) => rule.name).join(', ') }));
      if (result.animated.length > 0) parts.push(t('enhancedProducts.animationDone', { count: result.animated.length }));
      toasts.notify({ role: 'success', message: parts.length === 0 ? t('enhancedProducts.addMissingNothing') : parts.join(' ') });
      reload();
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
      setBackfillError(failure(error));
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
      reload();
    } catch (error) {
      setBackfillError(failure(error));
    } finally {
      setBusy(false);
    }
  };

  const cancelBackfill = async () => {
    try {
      await api.cancelBackfill();
      reload();
    } catch (error) {
      fail(error);
    }
  };

  const title = t('modules.enhancedProductRules');
  const purpose = t('enhancedProductRules.purpose');
  if (data === null) {
    return (
      <>
        <PageHeader title={title} subtitle={purpose} />
        {state.status === 'error' ? (
          <Alert tone="error" title={t('enhancedProducts.unavailable')}>
            {failure(state.error)}
          </Alert>
        ) : (
          <LoadingIndicator />
        )}
      </>
    );
  }

  /** The station holds at most `maxRules` rules: *New rule* and *Duplicate* wait for a removal. */
  const atLimit = data.rules.length >= data.maxRules;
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
    const known = [...data.compositions, ...data.composites].find((recipe) => recipe.id === example);
    return known?.title ?? example;
  };
  /** The credit of the tables a built-in recipe uses, when the rule names one that has it. */
  const creditText = (rule: RuleView): string | null => {
    if (rule.recipe.type === 'chain') return null;
    const example = rule.recipe.example;
    return [...data.compositions, ...data.composites].find((recipe) => recipe.id === example)?.credit ?? null;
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
  const madeText = (rule: RuleView): string =>
    rule.status === null
      ? t('enhancedProductRules.notCounted')
      : t('enhancedProducts.ruleCounts', {
          done: formatNumber(rule.status.done),
          failed: formatNumber(rule.status.failed),
          givenUp: formatNumber(rule.status.givenUp),
        });
  const lastMadeText = (rule: RuleView): string =>
    rule.status?.lastMade == null ? t('enhancedProductRules.neverMade') : `${formatDateTime(new Date(rule.status.lastMade), 'utc')} UTC`;
  const problemText = (rule: RuleView): string | null => (rule.problem === null ? null : `${rule.problem.field}: ${rule.problem.reason}`);
  const layersText = (rule: RuleView): string => {
    const layers = (['borders', 'states', 'grid'] as const).filter((layer) => rule.overlay?.[layer] === true).map((layer) => t(`enhancedProducts.layer.${layer}`));
    return layers.length === 0 ? t('enhancedProductRules.noLayers') : `${layers.join(', ')} · ${t(`enhancedProducts.colour.${rule.overlay?.colour ?? 'white'}`)}`;
  };

  const stateOf = (rule: RuleView): ItemState => {
    const problem = problemText(rule);
    if (problem !== null) return { name: 'Warning', reason: `${t('enhancedProducts.cannotRun')}: ${problem}` };
    if (!rule.enabled) return { name: 'Stopped', reason: t('enhancedProducts.ruleOff') };
    if (!data.enabled) return { name: 'Stopped', reason: t('enhancedProductRules.masterOff') };
    return running && data.backfill.rule === rule.id ? { name: 'Running' } : { name: 'Available' };
  };

  function actionsOf(rule: RuleView): ItemAction[] {
    if (!canProcess) return [];
    const actions: ItemAction[] = [
      {
        id: rule.enabled ? 'switch-off' : 'switch-on',
        label: rule.enabled ? t('enhancedProductRules.switchOff') : t('enhancedProductRules.switchOn'),
        quick: true,
        disabled: busy,
        onAct: () => {
          void toggle(rule);
        },
      },
    ];
    if (!advanced) return actions;
    actions.push(
      {
        id: 'preview',
        label: t('enhancedProducts.form.preview'),
        disabled: previewing !== null,
        onAct: () => {
          void navigate(collectionPath(RULES_MODULE, rule.id, 'preview'));
          void previewStored(rule);
        },
      },
      {
        id: 'duplicate',
        label: t('enhancedProducts.duplicate'),
        disabled: atLimit,
        onAct: () => {
          openNew({ ...formOf(`${rule.id}-copy`.slice(0, 64), definitionOf(rule)), name: t('enhancedProducts.copyName', { name: rule.name }) });
        },
      },
      {
        id: 'backfill',
        label: t('enhancedProducts.backfill.open'),
        disabled: running || rule.problem !== null,
        onAct: () => {
          const now = new Date();
          const day = new Date(now.getTime() - 24 * 3_600_000);
          setCounted(null);
          setBackfillError(null);
          setBackfill({ rule, from: day.toISOString().slice(0, 16), to: now.toISOString().slice(0, 16) });
        },
      },
      {
        id: 'remove',
        label: t('enhancedProducts.remove'),
        danger: true,
        onAct: () => {
          setRemoving(rule);
        },
      },
    );
    return actions;
  }

  function sectionsOf(rule: RuleView): ItemSection[] {
    const problem = problemText(rule);
    const rows: FactRow[] = [
      { id: 'id', label: t('enhancedProducts.form.id'), value: rule.id, mono: true },
      { id: 'state', label: t('enhancedProducts.column.state'), value: rule.enabled ? t('enhancedProducts.ruleOn') : t('enhancedProducts.ruleOff') },
      { id: 'kind', label: t('enhancedProducts.form.kind'), value: t(`enhancedProducts.kind.${rule.kind}`) },
      { id: 'makes', label: t('enhancedProducts.column.makes'), value: recipeText(rule) },
      { id: 'selects', label: t('enhancedProducts.column.selects'), value: selectsText(rule) },
      ...(creditText(rule) !== null ? [{ id: 'credit', label: t('enhancedProductRules.credit'), value: creditText(rule) ?? '' }] : []),
      { id: 'layers', label: t('enhancedProducts.form.overlay'), value: layersText(rule) },
      { id: 'legend', label: t('enhancedProducts.form.legend'), value: rule.legend ? t('enhancedProducts.ruleOn') : t('enhancedProducts.ruleOff') },
      ...(rule.recipe.type !== 'chain' ? [{ id: 'wait', label: t('enhancedProducts.form.wait'), value: formatNumber(rule.waitMinutes) }] : []),
      ...(rule.recipe.type === 'composition' ? [{ id: 'neighbour', label: t('enhancedProducts.form.neighbour'), value: formatNumber(rule.neighbourMinutes ?? 0) }] : []),
      { id: 'made', label: t('enhancedProductRules.made'), value: madeText(rule) },
      { id: 'lastMade', label: t('enhancedProductRules.lastMade'), value: lastMadeText(rule) },
      ...(rule.status?.lastError != null ? [{ id: 'lastError', label: t('enhancedProductRules.lastError'), value: rule.status.lastError }] : []),
      ...(problem !== null ? [{ id: 'problem', label: t('enhancedProducts.cannotRun'), value: problem }] : []),
    ];
    const overview: ItemSection = {
      id: 'overview',
      label: t('enhancedProductRules.section.overview'),
      blocks: [
        { kind: 'text', text: t('enhancedProductRules.sentence', { makes: `${t(`enhancedProducts.kind.${rule.kind}`)} (${recipeText(rule)})`, selects: selectsText(rule) }) },
        { kind: 'facts', rows },
      ],
    };
    const settings: ItemSection = {
      id: 'settings',
      label: t('enhancedProductRules.section.settings'),
      blocks: canProcess
        ? [
            { kind: 'text', text: t('enhancedProductRules.settingsNote') },
            {
              kind: 'settings',
              groups: ruleSettingsGroups(t, formOf(rule.id, definitionOf(rule)), choices),
              save: (changes) => saveSettings(rule, changes),
            },
          ]
        : [{ kind: 'text', text: t('enhancedProductRules.viewOnly') }],
    };
    if (!advanced || !canProcess) return [overview, settings];
    const preview = previews[rule.id];
    const previewSection: ItemSection = {
      id: 'preview',
      label: t('enhancedProductRules.section.preview'),
      blocks: [
        { kind: 'text', text: t('enhancedProductRules.previewNote') },
        {
          kind: 'live',
          summary: t('enhancedProducts.form.preview'),
          content: (
            <div className="enhanced-rule-preview">
              <Button variant="secondary" disabled={previewing !== null} onClick={() => void previewStored(rule)}>
                {t('enhancedProducts.form.preview')}
              </Button>
              {previewing === rule.id && <LoadingIndicator />}
              {preview !== undefined && <PreviewFigure preview={preview} />}
            </div>
          ),
        },
      ],
    };
    return [overview, settings, previewSection];
  }

  function itemOf(rule: RuleView): CollectionItem {
    return {
      id: rule.id,
      name: rule.name,
      description: selectsText(rule),
      state: stateOf(rule),
      tag: t(`enhancedProducts.kind.${rule.kind}`),
      summary: { makes: recipeText(rule), made: madeText(rule), lastMade: lastMadeText(rule) },
      actions: actionsOf(rule),
      sections: sectionsOf(rule),
    };
  }

  const toolbar = (
    <div className="enhanced-products-toolbar">
      <p role="status" data-testid="enhanced-products-state">
        <Badge tone={data.enabled ? 'success' : undefined}>{data.enabled ? t('enhancedProducts.badgeOn') : t('enhancedProducts.badgeOff')}</Badge>{' '}
        {data.enabled
          ? t('enhancedProducts.on', { count: data.rules.filter((rule) => rule.enabled && rule.problem === null).length })
          : t('enhancedProductRules.off')}{' '}
        <Link to="/configuration?section=images">{t('enhancedProductRules.masterLink')}</Link>
      </p>
      {data.backfill !== null && <BackfillProgress backfill={data.backfill} onCancel={advanced && canProcess ? () => void cancelBackfill() : undefined} />}
      {advanced && canProcess ? (
        <div className="structured-actions">
          <Button
            variant="secondary"
            onClick={() => {
              setResetting(true);
            }}
          >
            {t('enhancedProducts.reset')}
          </Button>
          <Button
            variant="secondary"
            disabled={data.missingBuiltIn.length === 0 && data.animationUpgradable.length === 0}
            onClick={() => {
              setAlsoAnimate(true);
              setAdding(true);
            }}
          >
            {data.missingBuiltIn.length === 0 && data.animationUpgradable.length > 0
              ? t('enhancedProducts.animationOnly', { count: data.animationUpgradable.length })
              : data.missingBuiltIn.length === 1
                ? t('enhancedProducts.addMissingOne')
                : t('enhancedProducts.addMissing', { count: formatNumber(data.missingBuiltIn.length) })}
          </Button>
          {data.missingBuiltIn.length === 0 && data.animationUpgradable.length === 0 && (
            <span className="field-help">{t('enhancedProducts.addMissingNone')}</span>
          )}
          {atLimit && <span className="field-help">{t('enhancedProductRules.atLimit', { count: data.maxRules })}</span>}
        </div>
      ) : advanced ? null : (
        <p className="field-help">{t('enhancedProducts.advancedHint')}</p>
      )}
      <p className="field-help">
        <Link to={ENHANCEMENT_PATH}>{t('enhancedProducts.manual')}</Link>
      </p>
    </div>
  );

  const description: ScreenDescription = {
    module: RULES_MODULE,
    title,
    purpose,
    noun: { one: t('enhancedProductRules.noun.one'), many: t('enhancedProductRules.noun.many') },
    add:
      advanced && canProcess && !atLimit
        ? {
            label: t('enhancedProductRules.add'),
            onAdd: () => {
              openNew(formOf('', NEW_RULE));
            },
          }
        : undefined,
    summaryColumns: [
      { id: 'makes', label: t('enhancedProducts.column.makes') },
      { id: 'made', label: t('enhancedProductRules.made') },
      { id: 'lastMade', label: t('enhancedProductRules.lastMade') },
    ],
    items: data.rules.map(itemOf),
    empty: { title: t('enhancedProductRules.emptyTitle'), text: t('enhancedProducts.none') },
    toolbar,
  };

  return (
    <>
      <CollectionScreen description={description} />
      <NewRuleDialog
        form={creating}
        errors={formErrors}
        busy={busy}
        tables={choices.tables}
        compositions={data.compositions}
        composites={data.composites}
        preview={draftPreview}
        onChange={(change) => {
          setCreating((current) => (current === null ? null : { ...current, ...change }));
        }}
        onPreview={() => void previewDraft()}
        onCancel={() => {
          setCreating(null);
        }}
        onSave={() => void create()}
      />
      <BackfillDialog
        range={backfill}
        counted={counted}
        error={backfillError}
        busy={busy}
        maxDays={data.maxBackfillDays}
        onChange={(range) => {
          setCounted(null);
          setBackfill(range);
        }}
        onCount={() => void countBackfill()}
        onCancel={() => {
          setBackfill(null);
        }}
        onStart={() => void startBackfill()}
      />
      <ConfirmDialog
        open={removing !== null}
        title={t('enhancedProducts.removeTitle')}
        message={t('enhancedProducts.removeText', { name: removing?.name ?? '' })}
        confirmLabel={t('enhancedProducts.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        tone="danger"
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => void remove()}
      />
      <ConfirmDialog
        open={adding}
        title={data.missingBuiltIn.length === 0 ? t('enhancedProducts.animationTitle') : t('enhancedProducts.addMissingTitle')}
        message={
          <>
            {data.missingBuiltIn.length > 0 && (
              <>
                <p>{t('enhancedProducts.addMissingText')}</p>
                <ul data-testid="add-missing-names">
                  {data.missingBuiltIn.map((rule) => (
                    <li key={rule.id}>{rule.name}</li>
                  ))}
                </ul>
                <p>{t('enhancedProducts.addMissingAnimation')}</p>
              </>
            )}
            {data.animationUpgradable.length > 0 && (
              <>
                <label className="kind-option">
                  <input
                    type="checkbox"
                    checked={alsoAnimate}
                    onChange={(event) => {
                      setAlsoAnimate(event.target.checked);
                    }}
                  />
                  <span>{t('enhancedProducts.animationAlso', { count: data.animationUpgradable.length })}</span>
                </label>
                <p className="field-help">{t('enhancedProducts.animationHelp')}</p>
                <ul data-testid="animation-upgradable-names">
                  {data.animationUpgradable.map((rule) => (
                    <li key={rule.id}>{rule.name}</li>
                  ))}
                </ul>
              </>
            )}
          </>
        }
        confirmLabel={data.missingBuiltIn.length === 0 ? t('enhancedProducts.animationConfirm') : t('enhancedProducts.addMissingConfirm')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setAdding(false);
        }}
        onConfirm={() => void addMissing()}
      />
      <ConfirmDialog
        open={resetting}
        title={t('enhancedProducts.resetTitle')}
        message={t('enhancedProducts.resetText')}
        confirmLabel={t('enhancedProducts.reset')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setResetting(false);
        }}
        onConfirm={() => void reset()}
      />
    </>
  );
}
