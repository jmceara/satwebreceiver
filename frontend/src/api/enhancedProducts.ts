// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The automatic enhanced products resources (task 249, `docs/modules/swr-api.md#automatic-enhanced-products`): the
 * master switch, the rules with what each did and whether it can run, saving, removing and resetting them, the
 * preview of a rule on a recent product and the back-fill of a rule over a time range.
 */
import type { ApiClient } from './client';
import { postPicture, type PreviewResult } from './enhancement';

/** The product kind of the outputs of a rule. */
export const RULE_KINDS = ['enhanced', 'false-colour', 'composite'] as const;
export type RuleKind = (typeof RULE_KINDS)[number];

/** What a rule makes: an operation chain, a built-in composition or a built-in composite. */
export type RuleRecipe =
  | { readonly type: 'chain'; readonly steps: readonly { readonly id: string; readonly parameters?: Record<string, unknown> }[] }
  | { readonly type: 'composition'; readonly example: string }
  | { readonly type: 'composite'; readonly example: string };

export const OVERLAY_COLOURS = ['white', 'black', 'gray'] as const;
export type OverlayColour = (typeof OVERLAY_COLOURS)[number];

export interface RuleOverlay {
  readonly borders: boolean;
  readonly states: boolean;
  readonly grid: boolean;
  readonly colour: OverlayColour;
}

/** A rule as the configuration holds it. */
export interface RuleDefinition {
  readonly name: string;
  readonly enabled: boolean;
  readonly kind: RuleKind;
  readonly satellites: readonly string[];
  readonly regions: readonly string[];
  readonly channels: readonly string[];
  readonly products: readonly string[];
  readonly recipe: RuleRecipe;
  readonly overlay: RuleOverlay | null;
  readonly legend: boolean;
  readonly waitMinutes: number;
  /** Task 446: how many minutes apart the scan of another channel may be after the wait (1 to 15); absent or 0: one scan only. */
  readonly neighbourMinutes?: number | undefined;
  /** Task 392: the frames of the animation of the newest outputs of a product line (2 to 48); absent or 0: none. */
  readonly animationFrames?: number | undefined;
  /** Task 392: how long one frame of that animation is shown, in milliseconds (100 to 2000). */
  readonly animationFrameMs?: number | undefined;
  readonly description?: string | undefined;
}

/** What one rule did since the application started. */
export interface RuleStatus {
  readonly done: number;
  readonly skipped: number;
  readonly failed: number;
  readonly givenUp: number;
  readonly replaced: number;
  readonly lastError: string | null;
  readonly lastMade: string | null;
}

/** A rule with its identifier, why it cannot run (`null`: it can), the channels it needs and what it did. */
export interface RuleView extends RuleDefinition {
  readonly id: string;
  readonly problem: { readonly field: string; readonly reason: string } | null;
  readonly needs: readonly string[];
  readonly status: RuleStatus | null;
}

export interface ProductCounters {
  readonly waiting: number;
  readonly done: number;
  readonly skipped: number;
  readonly givenUp: number;
  readonly failed: number;
  readonly dropped: number;
}

export interface BackfillState {
  readonly rule: string;
  readonly from: string;
  readonly to: string;
  readonly total: number;
  readonly processed: number;
  readonly made: number;
  readonly skipped: number;
  readonly failed: number;
  readonly running: boolean;
  readonly cancelled: boolean;
}

/** A built-in recipe a rule can name. */
export interface BuiltInRecipe {
  readonly id: string;
  readonly title: string;
  readonly note: string;
  readonly requires: readonly string[];
  /** The credit of the tables or curves it uses, when it uses any (task 380). */
  readonly credit: string | null;
}

/** A built-in rule the station does not have; `enabled` is the built-in's default state. */
export interface MissingRule {
  readonly id: string;
  readonly name: string;
  readonly enabled: boolean;
}

/** `POST /api/v1/images/enhanced-products/add-missing`: what was added and the new state. */
export interface AddedRules {
  readonly added: readonly MissingRule[];
  /** The unedited built-in rules that were given the animation (task 400; empty unless asked). */
  readonly animated: readonly MissingRule[];
  readonly state: EnhancedProductsState;
}

/** `GET /api/v1/images/enhanced-products`. */
export interface EnhancedProductsState {
  readonly enabled: boolean;
  readonly running: boolean;
  readonly counters: ProductCounters | null;
  readonly backfill: BackfillState | null;
  readonly rules: readonly RuleView[];
  /** The built-in rules this station does not have, by identifier (task 398). */
  readonly missingBuiltIn: readonly MissingRule[];
  /** The unedited built-in rules saved without the animation, which the action can give it (task 400). */
  readonly animationUpgradable: readonly MissingRule[];
  readonly compositions: readonly BuiltInRecipe[];
  readonly composites: readonly BuiltInRecipe[];
  readonly maxRules: number;
  readonly maxBackfillDays: number;
}

export interface BackfillCount {
  readonly count: number;
  readonly truncated: boolean;
}

type Json = Record<string, unknown>;
const isObject = (value: unknown): value is Json => typeof value === 'object' && value !== null && !Array.isArray(value);
const isText = (value: unknown): value is string => typeof value === 'string';
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const isTexts = (value: unknown): value is string[] => Array.isArray(value) && value.every(isText);

function isRecipe(value: unknown): value is RuleRecipe {
  if (!isObject(value)) return false;
  if (value['type'] === 'chain') return Array.isArray(value['steps']) && value['steps'].every((step) => isObject(step) && isText(step['id']));
  return (value['type'] === 'composition' || value['type'] === 'composite') && isText(value['example']);
}

function isOverlay(value: unknown): value is RuleOverlay | null {
  return (
    value === null ||
    (isObject(value) &&
      typeof value['borders'] === 'boolean' &&
      typeof value['states'] === 'boolean' &&
      typeof value['grid'] === 'boolean' &&
      (OVERLAY_COLOURS as readonly unknown[]).includes(value['colour']))
  );
}

function isRuleStatus(value: unknown): value is RuleStatus {
  return (
    isObject(value) &&
    ['done', 'skipped', 'failed', 'givenUp', 'replaced'].every((key) => isCount(value[key])) &&
    isTextOrNull(value['lastError']) &&
    isTextOrNull(value['lastMade'])
  );
}

export function isRuleView(value: unknown): value is RuleView {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isText(value['name']) &&
    typeof value['enabled'] === 'boolean' &&
    (RULE_KINDS as readonly unknown[]).includes(value['kind']) &&
    ['satellites', 'regions', 'channels', 'products', 'needs'].every((key) => isTexts(value[key])) &&
    isRecipe(value['recipe']) &&
    isOverlay(value['overlay']) &&
    typeof value['legend'] === 'boolean' &&
    isCount(value['waitMinutes']) &&
    (value['neighbourMinutes'] === undefined || isCount(value['neighbourMinutes'])) &&
    (value['animationFrames'] === undefined || isCount(value['animationFrames'])) &&
    (value['animationFrameMs'] === undefined || isCount(value['animationFrameMs'])) &&
    (value['problem'] === null || (isObject(value['problem']) && isText(value['problem']['field']) && isText(value['problem']['reason']))) &&
    (value['status'] === null || isRuleStatus(value['status']))
  );
}

function isCounters(value: unknown): value is ProductCounters {
  return isObject(value) && ['waiting', 'done', 'skipped', 'givenUp', 'failed', 'dropped'].every((key) => isCount(value[key]));
}

export function isBackfillState(value: unknown): value is BackfillState {
  return (
    isObject(value) &&
    isText(value['rule']) &&
    isText(value['from']) &&
    isText(value['to']) &&
    ['total', 'processed', 'made', 'skipped', 'failed'].every((key) => isCount(value[key])) &&
    typeof value['running'] === 'boolean' &&
    typeof value['cancelled'] === 'boolean'
  );
}

function isBuiltIn(value: unknown): value is BuiltInRecipe {
  return isObject(value) && isText(value['id']) && isText(value['title']) && isText(value['note']) && isTexts(value['requires']) && isTextOrNull(value['credit']);
}

const isMissingRule = (value: unknown): value is MissingRule =>
  isObject(value) && isText(value['id']) && isText(value['name']) && typeof value['enabled'] === 'boolean';

export function isEnhancedProductsState(value: unknown): value is EnhancedProductsState {
  return (
    isObject(value) &&
    typeof value['enabled'] === 'boolean' &&
    typeof value['running'] === 'boolean' &&
    (value['counters'] === null || isCounters(value['counters'])) &&
    (value['backfill'] === null || isBackfillState(value['backfill'])) &&
    Array.isArray(value['rules']) &&
    value['rules'].every(isRuleView) &&
    Array.isArray(value['missingBuiltIn']) &&
    value['missingBuiltIn'].every(isMissingRule) &&
    Array.isArray(value['animationUpgradable']) &&
    value['animationUpgradable'].every(isMissingRule) &&
    Array.isArray(value['compositions']) &&
    value['compositions'].every(isBuiltIn) &&
    Array.isArray(value['composites']) &&
    value['composites'].every(isBuiltIn) &&
    isCount(value['maxRules']) &&
    isCount(value['maxBackfillDays'])
  );
}

function isAddedRules(value: unknown): value is AddedRules {
  return (
    isObject(value) &&
    Array.isArray(value['added']) &&
    value['added'].every(isMissingRule) &&
    Array.isArray(value['animated']) &&
    value['animated'].every(isMissingRule) &&
    isEnhancedProductsState(value['state'])
  );
}

function isBackfillCount(value: unknown): value is BackfillCount {
  return isObject(value) && isCount(value['count']) && typeof value['truncated'] === 'boolean';
}

const isNothing = (value: unknown): value is null => value === null;

/** The definition of a rule view, as a save sends it. */
export function definitionOf(rule: RuleView): RuleDefinition {
  return {
    name: rule.name,
    enabled: rule.enabled,
    kind: rule.kind,
    satellites: rule.satellites,
    regions: rule.regions,
    channels: rule.channels,
    products: rule.products,
    recipe: rule.recipe,
    overlay: rule.overlay,
    legend: rule.legend,
    waitMinutes: rule.waitMinutes,
    ...(rule.neighbourMinutes !== undefined && { neighbourMinutes: rule.neighbourMinutes }),
    ...(rule.animationFrames !== undefined && { animationFrames: rule.animationFrames }),
    ...(rule.animationFrameMs !== undefined && { animationFrameMs: rule.animationFrameMs }),
    ...(rule.description !== undefined && { description: rule.description }),
  };
}

/** The automatic enhanced products resources the interface uses. */
export interface EnhancedProductsApi {
  getState: (options?: { signal?: AbortSignal }) => Promise<EnhancedProductsState>;
  setEnabled: (enabled: boolean) => Promise<EnhancedProductsState>;
  saveRule: (id: string, rule: RuleDefinition) => Promise<RuleView>;
  removeRule: (id: string) => Promise<null>;
  reset: () => Promise<EnhancedProductsState>;
  /** `enableAnimation` also gives the built-in animation to the unedited built-in rules that have none. */
  addMissing: (enableAnimation?: boolean) => Promise<AddedRules>;
  preview: (rule: RuleDefinition, maxSide: number, signal: AbortSignal) => Promise<PreviewResult>;
  countBackfill: (id: string, from: string, to: string) => Promise<BackfillCount>;
  startBackfill: (id: string, from: string, to: string) => Promise<BackfillState>;
  cancelBackfill: () => Promise<null>;
}

export const ENHANCED_PRODUCTS_BASE = '/api/v1/images/enhanced-products';
const rulePath = (id: string) => `${ENHANCED_PRODUCTS_BASE}/rules/${encodeURIComponent(id)}`;

/** The resources over a client. */
export function enhancedProductsApi(
  client: Pick<ApiClient, 'request'>,
  fetcher?: typeof fetch,
): EnhancedProductsApi {
  const { request } = client;
  return {
    getState: (options) => request(ENHANCED_PRODUCTS_BASE, isEnhancedProductsState, options),
    setEnabled: (enabled) =>
      request(`${ENHANCED_PRODUCTS_BASE}/enabled`, isEnhancedProductsState, { method: 'PUT', body: { enabled } }),
    saveRule: (id, rule) => request(rulePath(id), isRuleView, { method: 'PUT', body: rule }),
    removeRule: (id) => request(rulePath(id), isNothing, { method: 'DELETE' }),
    reset: () => request(`${ENHANCED_PRODUCTS_BASE}/reset`, isEnhancedProductsState, { method: 'POST', body: {} }),
    addMissing: (enableAnimation = false) =>
      request(`${ENHANCED_PRODUCTS_BASE}/add-missing${enableAnimation ? '?enableAnimation=true' : ''}`, isAddedRules, { method: 'POST', body: {} }),
    preview: (rule, maxSide, signal) => postPicture(`${ENHANCED_PRODUCTS_BASE}/preview`, { rule, maxSide }, signal, fetcher),
    countBackfill: (id, from, to) =>
      request(
        `${rulePath(id)}/backfill?from=${encodeURIComponent(from)}&to=${encodeURIComponent(to)}`,
        isBackfillCount,
      ),
    startBackfill: (id, from, to) =>
      request(`${rulePath(id)}/backfill`, isBackfillState, { method: 'POST', body: { from, to } }),
    cancelBackfill: () => request(`${ENHANCED_PRODUCTS_BASE}/backfill`, isNothing, { method: 'DELETE' }),
  };
}
