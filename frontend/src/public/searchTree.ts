// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The filter a visitor builds in the public gallery (task 393): a tree of groups (`and`/`or`) and conditions, its
 * check against the catalog the server serves, its translation to the body of `POST …/gallery/search`, a readable
 * summary and the compact form kept in the page address. The server checks every bound again; this is only so the page
 * says what is wrong before asking. Nothing here imports the authenticated client.
 */
import type { PublicSearchCatalog, PublicSearchCondition, PublicSearchNode } from '../api/publicGallery';

export type Join = 'and' | 'or';

/** A condition as the visitor edits it: the text, the picks or the two days, by the type of the field. */
export interface ConditionDraft {
  readonly kind: 'condition';
  readonly id: number;
  readonly field: string;
  readonly operator: string;
  /** `eq` and `contains`; for a free-text `in`, the values separated by commas. */
  readonly text: string;
  /** `eq` and `in` of a field with a list of values. */
  readonly picks: readonly string[];
  /** `between`: UTC days, `YYYY-MM-DD`, or empty. */
  readonly from: string;
  readonly to: string;
}

export interface GroupDraft {
  readonly kind: 'group';
  readonly id: number;
  readonly op: Join;
  readonly children: readonly NodeDraft[];
}

export type NodeDraft = ConditionDraft | GroupDraft;

/** The most the page lets a visitor build on its own, leaving room for the text box, chips, period and region. */
export interface BuilderLimits {
  readonly maxDepth: number;
  readonly maxConditions: number;
  readonly maxInValues: number;
  readonly minContainsChars: number;
  readonly maxValueBytes: number;
}

/** Conditions the page itself adds to a search: the text, the products, the region and the period. */
export const RESERVED_CONDITIONS = 4;
/** The longest address parameter the page writes or reads. */
export const MAX_ENCODED_CHARS = 2_000;

/** What the page lets a visitor build, from the bounds of the server. */
export function builderLimits(limits: {
  readonly maxDepth: number;
  readonly maxConditions: number;
  readonly maxInValues: number;
  readonly minContainsChars: number;
  readonly maxValueBytes: number;
}): BuilderLimits {
  return {
    // The page ANDs its own conditions around the filter: one group level more.
    maxDepth: Math.max(1, limits.maxDepth - 1),
    maxConditions: Math.max(1, limits.maxConditions - RESERVED_CONDITIONS),
    maxInValues: limits.maxInValues,
    minContainsChars: limits.minContainsChars,
    maxValueBytes: limits.maxValueBytes,
  };
}

let counter = 0;
function nextId(): number {
  counter += 1;
  return counter;
}

export function emptyGroup(op: Join = 'and'): GroupDraft {
  return { kind: 'group', id: nextId(), op, children: [] };
}

export function newCondition(field: string, operator: string): ConditionDraft {
  return { kind: 'condition', id: nextId(), field, operator, text: '', picks: [], from: '', to: '' };
}

/** The same tree with `change` applied to the node `id`. */
export function updateNode(root: GroupDraft, id: number, change: (node: NodeDraft) => NodeDraft | null): GroupDraft {
  const walk = (node: NodeDraft): NodeDraft | null => {
    if (node.id === id) return change(node);
    if (node.kind === 'condition') return node;
    return { ...node, children: node.children.map(walk).filter((child): child is NodeDraft => child !== null) };
  };
  const result = walk(root);
  return result !== null && result.kind === 'group' ? result : root;
}

export function countConditions(node: NodeDraft): number {
  return node.kind === 'condition' ? 1 : node.children.reduce((sum, child) => sum + countConditions(child), 0);
}

/** How deep the groups nest: a lone group is 1. */
export function depthOf(node: NodeDraft): number {
  return node.kind === 'condition' ? 0 : 1 + node.children.reduce((deepest, child) => Math.max(deepest, depthOf(child)), 0);
}

/** The depth of the group `id` in `root` (the root is 1); 0 when it is not there. */
export function depthOfGroup(root: GroupDraft, id: number, depth = 1): number {
  if (root.id === id) return depth;
  for (const child of root.children) {
    if (child.kind === 'group') {
      const found = depthOfGroup(child, id, depth + 1);
      if (found > 0) return found;
    }
  }
  return 0;
}

const DAY_MS = 86_400_000;
const DAY = /^\d{4}-\d{2}-\d{2}$/;

function dayStart(day: string): number | null {
  if (!DAY.test(day)) return null;
  const time = Date.parse(`${day}T00:00:00Z`);
  return Number.isNaN(time) ? null : time;
}

/** How many characters (code points) a text has. */
export function charCount(text: string): number {
  return Array.from(text).length;
}

const isoDay = (time: number): string => new Date(time).toISOString().slice(0, 10);

function bytes(text: string): number {
  return new TextEncoder().encode(text).length;
}

/** A plain value: 1 to the byte limit, no control character, no blank at either end. */
function plainValue(value: string, limits: BuilderLimits): boolean {
  // eslint-disable-next-line no-control-regex
  return value !== '' && value === value.trim() && bytes(value) <= limits.maxValueBytes && !/[\u0000-\u001f\u007f-\u009f]/.test(value);
}

/** The values of a free-text `in`: the text split on commas, trimmed, without repeats. */
export function splitList(text: string): string[] {
  return [...new Set(text.split(',').map((part) => part.trim()).filter((part) => part !== ''))];
}

/** Which values a field offers as a list, if it does (`kind`, `product`). */
export type Choices = (field: string) => readonly string[] | undefined;

/** The value of the condition for the server, or `null` when it is not complete. */
export function conditionValue(
  condition: ConditionDraft,
  choices: Choices,
  limits: BuilderLimits,
): PublicSearchCondition['value'] | null {
  const listed = choices(condition.field);
  switch (condition.operator) {
    case 'eq': {
      const value = listed !== undefined ? (condition.picks[0] ?? '') : condition.text.trim();
      return plainValue(value, limits) && (listed === undefined || listed.includes(value)) ? value : null;
    }
    case 'in': {
      const values = listed !== undefined ? [...condition.picks] : splitList(condition.text);
      const valid =
        values.length > 0 &&
        values.length <= limits.maxInValues &&
        values.every((v) => plainValue(v, limits) && (listed === undefined || listed.includes(v)));
      return valid ? values : null;
    }
    case 'contains': {
      const value = condition.text.trim();
      return charCount(value) >= limits.minContainsChars && bytes(value) <= limits.maxValueBytes && plainValue(value, limits) ? value : null;
    }
    case 'between': {
      const from = condition.from === '' ? null : dayStart(condition.from);
      const to = condition.to === '' ? null : dayStart(condition.to);
      if ((condition.from !== '' && from === null) || (condition.to !== '' && to === null)) return null;
      if (from === null && to === null) return null;
      if (from !== null && to !== null && to < from) return null;
      return [from === null ? null : `${isoDay(from)}T00:00:00Z`, to === null ? null : `${isoDay(to + DAY_MS)}T00:00:00Z`];
    }
    default:
      return null;
  }
}

/** The identifiers of the conditions that are not complete or not valid. */
export function invalidConditions(node: NodeDraft, choices: Choices, limits: BuilderLimits): number[] {
  if (node.kind === 'condition') return conditionValue(node, choices, limits) === null ? [node.id] : [];
  return node.children.flatMap((child) => invalidConditions(child, choices, limits));
}

/**
 * The tree for the server: a group without a condition is left out, a group with one child stays a group. `null` when the
 * tree holds no condition. The conditions must be complete (see {@link invalidConditions}).
 */
export function toApi(node: NodeDraft, choices: Choices, limits: BuilderLimits): PublicSearchNode | null {
  if (node.kind === 'condition') {
    const value = conditionValue(node, choices, limits);
    return value === null ? null : { field: node.field, operator: node.operator, value };
  }
  const children = node.children
    .map((child) => toApi(child, choices, limits))
    .filter((child): child is PublicSearchNode => child !== null);
  return children.length === 0 ? null : { op: node.op, children };
}

/**
 * The filter of a search: the visitor's tree and the conditions of the page (text, products, region, period) all
 * ANDed. The visitor's tree is spliced in when its group is an AND, so the nesting stays within the server's depth.
 */
export function composeFilter(user: PublicSearchNode | null, extras: readonly PublicSearchNode[]): PublicSearchNode | undefined {
  const children: PublicSearchNode[] = [...extras];
  if (user !== null) {
    if ('children' in user && user.op === 'and') children.push(...user.children);
    else children.push(user);
  }
  if (children.length === 0) return undefined;
  const [only] = children;
  return children.length === 1 && only !== undefined ? only : { op: 'and', children };
}

/** The words a summary is made of. */
export interface SummaryWords {
  readonly field: (field: string) => string;
  readonly operator: (field: string, operator: string) => string;
  readonly value: (field: string, value: string) => string;
  readonly and: string;
  readonly or: string;
  /** A day, as the visitor reads it. */
  readonly day: (day: string) => string;
}

function describeCondition(condition: PublicSearchCondition, words: SummaryWords): string {
  const { field, operator, value } = condition;
  const head = `${words.field(field)} ${words.operator(field, operator)}`;
  if (operator === 'between' && Array.isArray(value)) {
    const [from, before] = value as readonly (string | null)[];
    const first = typeof from === 'string' ? words.day(from.slice(0, 10)) : null;
    const last = typeof before === 'string' ? words.day(isoDay(Date.parse(before) - DAY_MS)) : null;
    return `${head} ${[first, last].map((part) => part ?? '…').join(' – ')}`;
  }
  const shown = Array.isArray(value) ? (value as readonly string[]).map((v) => words.value(field, v)).join(', ') : words.value(field, String(value));
  return `${head} ${shown}`;
}

/** "Channel is 13 and (Region is Full disk or Region is Americas)": a readable line for a filter. */
export function summary(node: PublicSearchNode, words: SummaryWords, nested = false): string {
  if (!('children' in node)) return describeCondition(node, words);
  const joiner = ` ${node.op === 'and' ? words.and : words.or} `;
  const text = node.children.map((child) => summary(child, words, true)).join(joiner);
  return nested && node.children.length > 1 ? `(${text})` : text;
}

// ---- the address -------------------------------------------------------------------------------------------------

/** The filter as one address parameter: the JSON of the tree in base64url. */
export function encodeFilter(node: PublicSearchNode): string {
  const binary = Array.from(new TextEncoder().encode(JSON.stringify(node)), (byte) => String.fromCharCode(byte)).join('');
  return btoa(binary).replace(/\+/g, '-').replace(/\//g, '_').replace(/=+$/, '');
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

interface Walk {
  conditions: number;
}

function parseCondition(
  value: Record<string, unknown>,
  catalog: PublicSearchCatalog,
  choices: Choices,
): ConditionDraft | null {
  const { field, operator, ...rest } = value;
  if (typeof field !== 'string' || typeof operator !== 'string') return null;
  if (Object.keys(rest).some((key) => key !== 'value')) return null;
  const entry = catalog.fields.find((f) => f.field === field);
  if (entry === undefined || !entry.operators.includes(operator)) return null;
  const draft = newCondition(field, operator);
  const raw = rest['value'];
  const listed = choices(field);
  switch (operator) {
    case 'eq':
    case 'contains':
      if (typeof raw !== 'string') return null;
      return listed !== undefined ? { ...draft, picks: [raw] } : { ...draft, text: raw };
    case 'in':
      if (!Array.isArray(raw) || !raw.every((v): v is string => typeof v === 'string')) return null;
      return listed !== undefined ? { ...draft, picks: raw } : { ...draft, text: raw.join(', ') };
    case 'between': {
      if (!Array.isArray(raw) || raw.length !== 2) return null;
      const [from, before] = raw as unknown[];
      const day = (v: unknown, back: number): string | null | undefined => {
        if (v === null) return '';
        if (typeof v !== 'string' || !/^\d{4}-\d{2}-\d{2}T00:00:00Z$/.test(v)) return undefined;
        const time = Date.parse(v);
        return Number.isNaN(time) ? undefined : isoDay(time - back);
      };
      const first = day(from, 0);
      const last = day(before, DAY_MS);
      return first === undefined || last === undefined || first === null || last === null ? null : { ...draft, from: first, to: last };
    }
    default:
      return null;
  }
}

function parseNode(
  value: unknown,
  catalog: PublicSearchCatalog,
  choices: Choices,
  limits: BuilderLimits,
  depth: number,
  walk: Walk,
): NodeDraft | null {
  if (!isRecord(value)) return null;
  if (!('op' in value) && !('children' in value)) {
    walk.conditions += 1;
    return walk.conditions > limits.maxConditions ? null : parseCondition(value, catalog, choices);
  }
  if (depth > limits.maxDepth) return null;
  if (Object.keys(value).some((key) => key !== 'op' && key !== 'children')) return null;
  const { op, children } = value;
  if ((op !== 'and' && op !== 'or') || !Array.isArray(children)) return null;
  const parsed: NodeDraft[] = [];
  for (const child of children) {
    const node = parseNode(child, catalog, choices, limits, depth + 1, walk);
    if (node === null) return null;
    parsed.push(node);
  }
  return { kind: 'group', id: nextId(), op, children: parsed };
}

/**
 * The tree in an address parameter, or `null` when it is not one the page would have written: too long, not base64url
 * JSON, a field or operator the catalog does not offer, a value that does not pass, or beyond the bounds. The result is
 * always a group, and every condition is complete.
 */
export function decodeFilter(
  text: string,
  catalog: PublicSearchCatalog,
  choices: Choices,
  limits: BuilderLimits,
): GroupDraft | null {
  if (text === '' || text.length > MAX_ENCODED_CHARS || !/^[A-Za-z0-9_-]+$/.test(text)) return null;
  let value: unknown;
  try {
    const binary = atob(text.replace(/-/g, '+').replace(/_/g, '/'));
    value = JSON.parse(new TextDecoder('utf-8', { fatal: true }).decode(Uint8Array.from(binary, (c) => c.charCodeAt(0))));
  } catch {
    return null;
  }
  const walk: Walk = { conditions: 0 };
  // A bare condition is a group of one.
  const root = isRecord(value) && !('op' in value) && !('children' in value) ? { op: 'and', children: [value] } : value;
  const node = parseNode(root, catalog, choices, limits, 1, walk);
  if (node === null || node.kind !== 'group') return null;
  return invalidConditions(node, choices, limits).length === 0 ? node : null;
}
