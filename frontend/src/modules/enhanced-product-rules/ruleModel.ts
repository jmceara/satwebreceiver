// SPDX-License-Identifier: GPL-3.0-or-later

import {
  OVERLAY_COLOURS,
  RULE_KINDS,
  type OverlayColour,
  type BuiltInRecipe,
  type RuleDefinition,
  type RuleKind,
} from '../../api/enhancedProducts';
import type { BuiltinTable } from '../../api/imageTables';
import type { Translator } from '../../i18n/translate';
import type { SettingField, SettingsGroup, SettingValue } from '../../shared/collection';

export const IDENTIFIER = /^[a-z0-9][a-z0-9-]{0,63}$/;
/** How often the screens read the state again while a back-fill runs, in milliseconds. */
export const BACKFILL_REFRESH_MS = 3_000;
export const REGIONS = ['FD', 'M1', 'M2'] as const;
/** The value of the colour table select that opens the steps as JSON. */
export const CUSTOM_STEPS = '__custom__';
export const RECIPE_TYPES = ['chain', 'composition', 'composite'] as const;
export type RecipeType = (typeof RECIPE_TYPES)[number];

/** The editor of a rule (task 249), as text where the operator types. */
export interface RuleForm {
  readonly id: string;
  readonly name: string;
  readonly kind: RuleKind;
  readonly enabled: boolean;
  readonly satellites: string;
  readonly regions: readonly string[];
  readonly channels: string;
  readonly products: string;
  readonly recipeType: RecipeType;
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
  /** Task 446: the minutes a neighbouring scan may be apart, `0` for one scan only. For a composition. */
  readonly neighbourMinutes: string;
  /** Task 392: the frames of the animation of the rule's newest outputs, `0` for none. */
  readonly animationFrames: string;
  /** Task 392: the time of one frame of that animation, in milliseconds. */
  readonly animationFrameMs: string;
}

const list = (text: string): string[] =>
  text
    .split(',')
    .map((part) => part.trim())
    .filter((part) => part !== '');

/** The colour table a chain names when it is one gradient or colour map step, else `CUSTOM_STEPS`. */
export function presetOf(rule: RuleDefinition): string {
  if (rule.recipe.type !== 'chain' || rule.recipe.steps.length !== 1) return CUSTOM_STEPS;
  const [step] = rule.recipe.steps;
  const preset = step?.parameters?.['preset'];
  return (step?.id === 'gradient' || step?.id === 'colormap') && typeof preset === 'string' && Object.keys(step.parameters ?? {}).length === 1
    ? `${step.id}:${preset}`
    : CUSTOM_STEPS;
}

export function formOf(id: string, rule: RuleDefinition): RuleForm {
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
    neighbourMinutes: String(rule.neighbourMinutes ?? 0),
    animationFrames: String(rule.animationFrames ?? 0),
    animationFrameMs: String(rule.animationFrameMs ?? DEFAULT_FRAME_MS),
  };
}

/** The default time of a frame of the animation of a rule, in milliseconds. */
export const DEFAULT_FRAME_MS = 500;

export const NEW_RULE: RuleDefinition = {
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

export type Built = { readonly ok: true; readonly rule: RuleDefinition } | { readonly ok: false; readonly errors: Record<string, string> };

/** The rule the form describes, or why it cannot be read, by field of the editor. */
export function buildRule(form: RuleForm, t: Translator['t']): Built {
  const errors: Record<string, string> = {};
  if (!IDENTIFIER.test(form.id)) errors['id'] = t('enhancedProducts.form.idInvalid');
  if (form.name.trim() === '') errors['name'] = t('enhancedProducts.form.nameRequired');
  const frames = Number(form.animationFrames.trim());
  if (!/^\d+$/.test(form.animationFrames.trim()) || frames === 1 || frames > 48) errors['animationFrames'] = t('enhancedProducts.form.animationFramesInvalid');
  const frameMs = Number(form.animationFrameMs.trim());
  if (frames > 1 && (!/^\d+$/.test(form.animationFrameMs.trim()) || frameMs < 100 || frameMs > 2000)) {
    errors['animationFrameMs'] = t('enhancedProducts.form.animationFrameMsInvalid');
  }
  const wait = Number(form.waitMinutes.trim());
  if (!/^\d+$/.test(form.waitMinutes.trim()) || wait < 1 || wait > 60) errors['waitMinutes'] = t('enhancedProducts.form.waitInvalid');
  const neighbour = form.recipeType === 'composition' ? Number(form.neighbourMinutes.trim()) : 0;
  if (form.recipeType === 'composition' && (!/^\d+$/.test(form.neighbourMinutes.trim()) || neighbour > 15)) {
    errors['neighbourMinutes'] = t('enhancedProducts.form.neighbourInvalid');
  }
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
      ...(neighbour > 0 && { neighbourMinutes: neighbour }),
      ...(frames > 1 && { animationFrames: frames, animationFrameMs: frameMs }),
    },
  };
}

/** A UTC moment of a `datetime-local` value read as UTC, as the API writes it. */
export function utcOf(local: string): string | null {
  return /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}$/.test(local) ? `${local}:00Z` : null;
}

/** The tables the colour table select offers: the gradients and colour maps. */
export function presetTables(tables: readonly BuiltinTable[]): readonly BuiltinTable[] {
  return tables.filter((table) => table.kind === 'gradient' || table.kind === 'colormap');
}

/** What the Settings section offers to choose from. */
export interface RuleChoices {
  readonly tables: readonly BuiltinTable[];
  readonly compositions: readonly BuiltInRecipe[];
  readonly composites: readonly BuiltInRecipe[];
}

/**
 * The options of the Settings section of a rule. The recipe of a composition and of a composite are
 * two fields, each drawn for its type, so each offers its own list.
 */
export const RULE_OPTIONS = [
  'id',
  'name',
  'kind',
  'recipeType',
  'preset',
  'steps',
  'composition',
  'composite',
  'waitMinutes',
  'neighbourMinutes',
  'channels',
  'products',
  'satellites',
  'regions',
  'borders',
  'states',
  'grid',
  'colour',
  'legend',
  'animationFrames',
  'animationFrameMs',
] as const;

/** The stored recipe of a type, or the first one offered when the rule makes another type. */
function exampleOf(form: RuleForm, type: 'composition' | 'composite', choices: RuleChoices): string {
  if (form.recipeType === type) return form.example;
  return (type === 'composition' ? choices.compositions : choices.composites)[0]?.id ?? '';
}

/**
 * The fields of the rule editor of task 249 in four groups, for the Settings section of a rule (task
 * 340, ADR-038 decision 6). The keys (`images.enhancementRules.<rule>.<option>`) are not listed in the
 * mode registry, so every field is advanced: the Simple mode switches a rule on or off and no more.
 */
export function ruleSettingsGroups(t: Translator['t'], form: RuleForm, choices: RuleChoices): SettingsGroup[] {
  const field = (option: (typeof RULE_OPTIONS)[number], rest: Omit<SettingField, 'key' | 'option'>): SettingField => ({
    key: `images.enhancementRules.${form.id}.${option}`,
    option,
    ...rest,
  });
  const chain = { option: 'recipeType', values: ['chain'] } as const;
  const presets = presetTables(choices.tables).map((table) => ({ value: `${table.kind}:${table.id}`, label: table.title }));
  const recipeChoices = (type: 'composition' | 'composite') => {
    const offered = (type === 'composition' ? choices.compositions : choices.composites).map((recipe) => ({
      value: recipe.id,
      label: `${recipe.title} (${recipe.requires.join(', ')})`,
    }));
    const stored = exampleOf(form, type, choices);
    // A recipe the rule names that the station no longer offers stays visible.
    return stored !== '' && !offered.some((choice) => choice.value === stored) ? [...offered, { value: stored, label: stored }] : offered;
  };
  const layer = (name: 'borders' | 'states' | 'grid') =>
    field(name, { label: t(`enhancedProducts.layer.${name}`), control: { type: 'switch' }, value: form[name] });

  return [
    {
      id: 'rule',
      label: t('enhancedProductRules.group.rule'),
      fields: [
        // The identifier names the product line of the outputs and the address: it is not changed.
        field('id', { label: t('enhancedProducts.form.id'), control: { type: 'choice', choices: [{ value: form.id, label: form.id }] }, value: form.id }),
        field('name', { label: t('enhancedProducts.form.name'), control: { type: 'text', maxLength: 64 }, value: form.name }),
        field('kind', {
          label: t('enhancedProducts.form.kind'),
          control: { type: 'choice', choices: RULE_KINDS.map((kind) => ({ value: kind, label: t(`enhancedProducts.kind.${kind}`) })) },
          value: form.kind,
        }),
      ],
    },
    {
      id: 'recipe',
      label: t('enhancedProductRules.group.recipe'),
      fields: [
        field('recipeType', {
          label: t('enhancedProducts.form.recipeType'),
          control: { type: 'choice', choices: RECIPE_TYPES.map((type) => ({ value: type, label: t(`enhancedProducts.recipeType.${type}`) })) },
          value: form.recipeType,
        }),
        field('preset', {
          label: t('enhancedProducts.form.preset'),
          help: t('enhancedProducts.form.presetHelp'),
          control: {
            type: 'choice',
            choices: [
              ...presets,
              ...(form.preset !== CUSTOM_STEPS && !presets.some((choice) => choice.value === form.preset) ? [{ value: form.preset, label: form.preset }] : []),
              { value: CUSTOM_STEPS, label: t('enhancedProducts.form.customSteps') },
            ],
          },
          value: form.preset,
          shownWhen: chain,
        }),
        field('steps', {
          label: t('enhancedProducts.form.steps'),
          help: t('enhancedProducts.form.stepsHelp'),
          control: { type: 'text', lines: 6 },
          value: form.steps,
          shownWhen: (valueOf) => valueOf('recipeType') === 'chain' && valueOf('preset') === CUSTOM_STEPS,
        }),
        field('composition', {
          label: t('enhancedProducts.form.example'),
          control: { type: 'choice', choices: recipeChoices('composition') },
          value: exampleOf(form, 'composition', choices),
          shownWhen: { option: 'recipeType', values: ['composition'] },
        }),
        field('composite', {
          label: t('enhancedProducts.form.example'),
          control: { type: 'choice', choices: recipeChoices('composite') },
          value: exampleOf(form, 'composite', choices),
          shownWhen: { option: 'recipeType', values: ['composite'] },
        }),
        field('waitMinutes', {
          label: t('enhancedProducts.form.wait'),
          help: t('enhancedProducts.form.waitHelp'),
          control: { type: 'number', min: 1, max: 60, step: 1 },
          value: Number(form.waitMinutes),
          shownWhen: (valueOf) => valueOf('recipeType') !== 'chain',
        }),
        field('neighbourMinutes', {
          label: t('enhancedProducts.form.neighbour'),
          help: t('enhancedProducts.form.neighbourHelp'),
          control: { type: 'number', min: 0, max: 15, step: 1 },
          value: Number(form.neighbourMinutes),
          shownWhen: { option: 'recipeType', values: ['composition'] },
        }),
      ],
    },
    {
      id: 'images',
      label: t('enhancedProductRules.group.images'),
      fields: [
        field('satellites', { label: t('enhancedProducts.form.satellites'), help: t('enhancedProducts.form.satellitesHelp'), control: { type: 'text' }, value: form.satellites }),
        field('regions', {
          label: t('enhancedProducts.form.regions'),
          control: { type: 'choices', groups: [{ choices: REGIONS.map((region) => ({ value: region, label: region })) }], allLabel: t('enhancedProductRules.allRegions') },
          value: form.regions,
        }),
        field('channels', {
          label: t('enhancedProducts.form.channels'),
          help: t('enhancedProducts.form.channelsHelp'),
          control: { type: 'text' },
          value: form.channels,
          shownWhen: chain,
        }),
        field('products', {
          label: t('enhancedProducts.form.products'),
          help: t('enhancedProducts.form.productsHelp'),
          control: { type: 'text' },
          value: form.products,
          shownWhen: chain,
        }),
      ],
    },
    {
      id: 'map',
      label: t('enhancedProductRules.group.map'),
      fields: [
        layer('borders'),
        layer('states'),
        layer('grid'),
        field('colour', {
          label: t('enhancedProducts.form.colour'),
          control: { type: 'choice', choices: OVERLAY_COLOURS.map((colour) => ({ value: colour, label: t(`enhancedProducts.colour.${colour}`) })) },
          value: form.colour,
        }),
        field('legend', { label: t('enhancedProducts.form.legend'), help: t('enhancedProducts.form.legendHelp'), control: { type: 'switch' }, value: form.legend }),
      ],
    },
    {
      id: 'animation',
      label: t('enhancedProductRules.group.animation'),
      fields: [
        field('animationFrames', {
          label: t('enhancedProducts.form.animationFrames'),
          help: t('enhancedProducts.form.animationFramesHelp'),
          control: { type: 'number', min: 0, max: 48, step: 1 },
          value: Number(form.animationFrames),
        }),
        field('animationFrameMs', {
          label: t('enhancedProducts.form.animationFrameMs'),
          help: t('enhancedProducts.form.animationFrameMsHelp'),
          control: { type: 'number', min: 100, max: 2000, step: 50 },
          value: Number(form.animationFrameMs),
          shownWhen: (valueOf) => Number(valueOf('animationFrames')) > 1,
        }),
      ],
    },
  ];
}

const text = (value: SettingValue | undefined, fallback: string): string =>
  value === undefined || typeof value === 'object' ? fallback : String(value);
const flag = (value: SettingValue | undefined, fallback: boolean): boolean => (typeof value === 'boolean' ? value : fallback);

/** The form of a stored rule with the changes of the Settings section, by option name. */
export function formWithChanges(form: RuleForm, changes: Readonly<Record<string, unknown>>, choices: RuleChoices): RuleForm {
  const value = (option: string) => changes[option] as SettingValue | undefined;
  const recipeType = text(value('recipeType'), form.recipeType) as RecipeType;
  const regions = value('regions');
  return {
    ...form,
    name: text(value('name'), form.name),
    kind: text(value('kind'), form.kind) as RuleKind,
    recipeType,
    preset: text(value('preset'), form.preset),
    steps: text(value('steps'), form.steps),
    example: recipeType === 'chain' ? '' : text(value(recipeType), exampleOf(form, recipeType, choices)),
    waitMinutes: text(value('waitMinutes'), form.waitMinutes),
    neighbourMinutes: text(value('neighbourMinutes'), form.neighbourMinutes),
    animationFrames: text(value('animationFrames'), form.animationFrames),
    animationFrameMs: text(value('animationFrameMs'), form.animationFrameMs),
    satellites: text(value('satellites'), form.satellites),
    regions: regions !== undefined && typeof regions === 'object' ? regions : form.regions,
    channels: text(value('channels'), form.channels),
    products: text(value('products'), form.products),
    borders: flag(value('borders'), form.borders),
    states: flag(value('states'), form.states),
    grid: flag(value('grid'), form.grid),
    colour: text(value('colour'), form.colour) as OverlayColour,
    legend: flag(value('legend'), form.legend),
  };
}

/**
 * The option of the Settings section a problem belongs to: a field of the editor (`steps`,
 * `example`) or a path of the server (`recipe.example`, `overlay.colour`), or `null`.
 */
export function optionOfProblem(path: string, form: RuleForm): string | null {
  const parts = path.split('.');
  const last = parts[parts.length - 1] ?? '';
  const parent = parts[parts.length - 2] ?? '';
  if (last === 'example' || (parent === 'recipe' && last === 'example')) return form.recipeType === 'chain' ? null : form.recipeType;
  if (parts.includes('steps') || (parent === 'recipe' && last === 'type' && form.recipeType === 'chain')) {
    return form.preset === CUSTOM_STEPS ? 'steps' : 'preset';
  }
  if (parent === 'recipe' && last === 'type') return 'recipeType';
  if (parent === 'overlay') return (RULE_OPTIONS as readonly string[]).includes(last) ? last : 'colour';
  const own = parts.find((part) => (RULE_OPTIONS as readonly string[]).includes(part) && part !== 'id');
  return own ?? null;
}
