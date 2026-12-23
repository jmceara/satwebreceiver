// SPDX-License-Identifier: GPL-3.0-or-later

import type { CatalogField, CatalogSource, FieldType, SortKey, WireGroup, WireNode } from './textSearchApi';

/**
 * The filter of the text search as the builder edits it (task 379): a typed tree of groups (AND or OR,
 * optionally negated) and conditions that is the one of the API (`docs/modules/swr-api.md`), with the
 * values kept as the text the person typed. Everything here is a pure function: the reducer, the
 * conversion to and from the request and the address, the checks and the summary in words, so they
 * are tested without the DOM.
 */

export interface DraftCondition {
  readonly kind: 'condition';
  readonly id: string;
  readonly field: string;
  readonly operator: string;
  /** The value, or the lower bound of a range. A date-time is `YYYY-MM-DDTHH:mm[:ss]` in UTC. */
  readonly value: string;
  /** The upper bound of a range. */
  readonly value2: string;
  /** The values of an *in* list. */
  readonly list: readonly string[];
}

export interface DraftGroup {
  readonly kind: 'group';
  readonly id: string;
  readonly op: 'and' | 'or';
  readonly not: boolean;
  readonly children: readonly DraftNode[];
}

export type DraftNode = DraftCondition | DraftGroup;

let counter = 0;
/** A fresh identifier for a node; only the builder uses it, never the server. */
export function nextId(): string {
  counter += 1;
  return `n${String(counter)}`;
}

export function emptyGroup(op: 'and' | 'or' = 'and'): DraftGroup {
  return { kind: 'group', id: nextId(), op, not: false, children: [] };
}

/** How an operator takes its value. */
export type OperatorClass = 'none' | 'single' | 'range' | 'list';

export function operatorClass(operator: string): OperatorClass {
  if (operator === 'is_empty' || operator === 'not_empty') return 'none';
  if (operator === 'between') return 'range';
  if (operator === 'in' || operator === 'not_in') return 'list';
  return 'single';
}

/** A new condition on `field`, with its first operator and no value. */
export function newCondition(field: CatalogField): DraftCondition {
  return {
    kind: 'condition',
    id: nextId(),
    field: field.key,
    operator: field.operators[0] ?? 'equals',
    value: field.type === 'enum' ? (field.values[0] ?? '') : field.type === 'boolean' ? 'true' : '',
    value2: '',
    list: [],
  };
}

// ---- The reducer. ----

export type FilterAction =
  | { readonly type: 'replace'; readonly root: DraftGroup }
  | { readonly type: 'clear' }
  | { readonly type: 'addCondition'; readonly group: string; readonly condition: DraftCondition }
  | { readonly type: 'addGroup'; readonly group: string; readonly child: DraftGroup }
  | { readonly type: 'remove'; readonly id: string }
  | { readonly type: 'setOp'; readonly group: string; readonly op: 'and' | 'or' }
  | { readonly type: 'setNot'; readonly group: string; readonly not: boolean }
  | { readonly type: 'setField'; readonly id: string; readonly field: CatalogField; readonly previous: CatalogField | undefined }
  | { readonly type: 'setOperator'; readonly id: string; readonly operator: string; readonly field: CatalogField }
  | { readonly type: 'setValue'; readonly id: string; readonly value: string }
  | { readonly type: 'setValue2'; readonly id: string; readonly value: string }
  | { readonly type: 'setList'; readonly id: string; readonly list: readonly string[] };

function mapNode(node: DraftNode, id: string, change: (node: DraftNode) => DraftNode): DraftNode {
  if (node.id === id) return change(node);
  if (node.kind === 'condition') return node;
  const children = node.children.map((child) => mapNode(child, id, change));
  return children.some((child, i) => child !== node.children[i]) ? { ...node, children } : node;
}

/** Removes a node; a subgroup left with no child goes too, the root only becomes empty. */
function removeNode(group: DraftGroup, id: string): DraftGroup {
  const children: DraftNode[] = [];
  for (const child of group.children) {
    if (child.id === id) continue;
    if (child.kind === 'group') {
      const inner = removeNode(child, id);
      if (inner.children.length === 0 && child.children.length > 0) continue;
      children.push(inner);
    } else children.push(child);
  }
  return { ...group, children };
}

/** The condition after its field changed: the operator and the values are reset when they no longer fit. */
export function withField(condition: DraftCondition, field: CatalogField, previous: CatalogField | undefined): DraftCondition {
  const sameType = previous?.type === field.type;
  const operatorFits = field.operators.includes(condition.operator);
  if (sameType && operatorFits && field.type !== 'enum') return { ...condition, field: field.key };
  const fresh = newCondition(field);
  return { ...fresh, id: condition.id };
}

/** The condition after its operator changed: the values it cannot use are dropped. */
export function withOperator(condition: DraftCondition, operator: string, field: CatalogField): DraftCondition {
  const before = operatorClass(condition.operator);
  const after = operatorClass(operator);
  let { value, value2, list } = condition;
  if (after === 'none') {
    value = '';
    value2 = '';
    list = [];
  } else if (after !== before) {
    // The value of the old class does not mean the same in the new one.
    value = field.type === 'enum' ? (field.values[0] ?? '') : field.type === 'boolean' ? 'true' : '';
    value2 = '';
    list = [];
  }
  return { ...condition, operator, value, value2, list };
}

export function filterReducer(state: DraftGroup, action: FilterAction): DraftGroup {
  switch (action.type) {
    case 'replace':
      return action.root;
    case 'clear':
      return emptyGroup(state.op);
    case 'addCondition':
    case 'addGroup': {
      const added = action.type === 'addCondition' ? action.condition : action.child;
      return mapNode(state, action.group, (node) =>
        node.kind === 'group' ? { ...node, children: [...node.children, added] } : node,
      ) as DraftGroup;
    }
    case 'remove':
      return removeNode(state, action.id);
    case 'setOp':
      return mapNode(state, action.group, (node) => (node.kind === 'group' ? { ...node, op: action.op } : node)) as DraftGroup;
    case 'setNot':
      return mapNode(state, action.group, (node) => (node.kind === 'group' ? { ...node, not: action.not } : node)) as DraftGroup;
    case 'setField':
      return mapNode(state, action.id, (node) =>
        node.kind === 'condition' ? withField(node, action.field, action.previous) : node,
      ) as DraftGroup;
    case 'setOperator':
      return mapNode(state, action.id, (node) =>
        node.kind === 'condition' ? withOperator(node, action.operator, action.field) : node,
      ) as DraftGroup;
    case 'setValue':
      return mapNode(state, action.id, (node) => (node.kind === 'condition' ? { ...node, value: action.value } : node)) as DraftGroup;
    case 'setValue2':
      return mapNode(state, action.id, (node) => (node.kind === 'condition' ? { ...node, value2: action.value } : node)) as DraftGroup;
    case 'setList':
      return mapNode(state, action.id, (node) => (node.kind === 'condition' ? { ...node, list: action.list } : node)) as DraftGroup;
  }
}

// ---- Counting and finding. ----

export function countConditions(node: DraftNode): number {
  return node.kind === 'condition' ? 1 : node.children.reduce((sum, child) => sum + countConditions(child), 0);
}

export function groupDepth(node: DraftNode): number {
  return node.kind === 'condition' ? 0 : 1 + Math.max(0, ...node.children.map(groupDepth));
}

/** Whether two trees say the same, ignoring the identifiers. */
export function sameFilter(a: DraftGroup, b: DraftGroup): boolean {
  return JSON.stringify(toWire(a, undefined).wire) === JSON.stringify(toWire(b, undefined).wire);
}

// ---- To and from the request. ----

export type IssueCode = 'required' | 'integer' | 'number' | 'datetime' | 'range' | 'tooLong' | 'tooMany';

/** A problem of a condition found before the request is sent. */
export interface Issue {
  readonly id: string;
  readonly code: IssueCode;
}

const DATETIME = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}(:\d{2})?$/;

/** The UTC time the API takes for a date-time typed as `YYYY-MM-DDTHH:mm[:ss]`; `null` when it is not one. */
export function wireDateTime(text: string): string | null {
  if (!DATETIME.test(text)) return null;
  const full = text.length === 16 ? `${text}:00` : text;
  const date = new Date(`${full}Z`);
  return Number.isNaN(date.getTime()) ? null : `${full}Z`;
}

/** The text a date-time input shows for a time of the API (RFC 3339 in UTC). */
export function inputDateTime(text: string): string {
  const match = /^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2})(?::(\d{2}))?/.exec(text);
  if (match === null) return text;
  const seconds = match[3];
  return seconds === undefined || seconds === '00' ? `${match[1] ?? ''}T${match[2] ?? ''}` : `${match[1] ?? ''}T${match[2] ?? ''}:${seconds}`;
}

type Scalar = string | number | boolean;

function typed(type: FieldType, text: string): { readonly value: Scalar } | { readonly issue: IssueCode } {
  const trimmed = type === 'text' ? text : text.trim();
  if (trimmed === '') return { issue: 'required' };
  switch (type) {
    case 'integer': {
      const n = Number(trimmed);
      return Number.isSafeInteger(n) ? { value: n } : { issue: 'integer' };
    }
    case 'decimal': {
      const n = Number(trimmed);
      return Number.isFinite(n) ? { value: n } : { issue: 'number' };
    }
    case 'datetime': {
      const time = wireDateTime(trimmed);
      return time === null ? { issue: 'datetime' } : { value: time };
    }
    case 'boolean':
      return trimmed === 'true' || trimmed === 'false' ? { value: trimmed === 'true' } : { issue: 'required' };
    default:
      return { value: trimmed };
  }
}

function compareScalars(a: Scalar, b: Scalar): number {
  return typeof a === 'number' && typeof b === 'number' ? a - b : String(a).localeCompare(String(b));
}

/**
 * The request filter of a tree, and the problems of its conditions. The structure is kept as it is, so
 * the index of a child in an error path of the server (`filter.children[1].children[0].value`) is the
 * index in the draft (an empty group is sent and ignored by the server). `wire` is `undefined` when
 * the tree has no condition at all: a search with no filter.
 */
export function toWire(
  root: DraftGroup,
  source: CatalogSource | undefined,
): { readonly wire: WireGroup | undefined; readonly issues: readonly Issue[] } {
  const issues: Issue[] = [];
  const specs = new Map(source?.fields.map((f) => [f.key, f]));
  const convert = (node: DraftNode): WireNode => {
    if (node.kind === 'group') {
      return { op: node.op, ...(node.not ? { not: true } : {}), children: node.children.map(convert) };
    }
    const spec = specs.get(node.field);
    const type: FieldType = spec?.type ?? 'text';
    const cls = operatorClass(node.operator);
    const base = { field: node.field, operator: node.operator };
    if (cls === 'none') return base;
    if (cls === 'single') {
      const result = typed(type, node.value);
      if ('issue' in result) {
        issues.push({ id: node.id, code: result.issue });
        return { ...base, value: node.value };
      }
      return { ...base, value: result.value };
    }
    if (cls === 'range') {
      const low = typed(type, node.value);
      const high = typed(type, node.value2);
      if ('issue' in low || 'issue' in high) {
        issues.push({ id: node.id, code: 'issue' in low ? low.issue : ('issue' in high ? high.issue : 'required') });
        return { ...base, values: [node.value, node.value2] };
      }
      const ordered = compareScalars(low.value, high.value) <= 0 ? [low.value, high.value] : [high.value, low.value];
      return { ...base, values: ordered };
    }
    const items = node.list.filter((text) => text.trim() !== '').map((text) => (type === 'text' ? text : text.trim()));
    if (items.length === 0) {
      issues.push({ id: node.id, code: 'required' });
      return { ...base, values: [] };
    }
    const values: Scalar[] = [];
    for (const item of items) {
      const result = typed(type, item);
      if ('issue' in result) {
        issues.push({ id: node.id, code: result.issue });
        return { ...base, values: items };
      }
      values.push(result.value);
    }
    return { ...base, values };
  };
  if (countConditions(root) === 0) return { wire: undefined, issues };
  return { wire: convert(root) as WireGroup, issues };
}

/** The ids of the conditions that the problems of the request point at, by the path of the server. */
export function nodeAtPath(root: DraftGroup, path: string): string | null {
  const parts = path.split('.');
  if (parts[0] !== 'filter') return null;
  let node: DraftNode = root;
  for (const part of parts.slice(1)) {
    const match = /^children\[(\d+)\]$/.exec(part);
    if (match === null) break;
    if (node.kind !== 'group') return null;
    const child: DraftNode | undefined = node.children[Number(match[1])];
    if (child === undefined) return null;
    node = child;
  }
  return node.id;
}

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

function scalarText(value: unknown, type: FieldType): string {
  if (typeof value === 'boolean') return String(value);
  if (typeof value === 'number') return String(value);
  if (typeof value !== 'string') return '';
  return type === 'datetime' ? inputDateTime(value) : value;
}

/**
 * The tree of a filter of the API (from an address or a saved filter). What the catalogue does not know
 * (a field of another source, an operator the type does not take) is left out rather than guessed; a
 * single condition becomes a root with one child.
 */
export function fromWire(wire: unknown, source: CatalogSource | undefined): DraftGroup {
  const specs = new Map(source?.fields.map((f) => [f.key, f]));
  const convert = (node: unknown, depth: number): DraftNode | null => {
    if (!isRecord(node) || depth > 16) return null;
    if (Array.isArray(node['children']) || node['op'] !== undefined) {
      const op = node['op'] === 'or' ? 'or' : 'and';
      const children = (Array.isArray(node['children']) ? node['children'] : [])
        .map((child) => convert(child, depth + 1))
        .filter((child): child is DraftNode => child !== null);
      return { kind: 'group', id: nextId(), op, not: node['not'] === true, children };
    }
    const spec = typeof node['field'] === 'string' ? specs.get(node['field']) : undefined;
    const operator = node['operator'];
    if (spec === undefined || typeof operator !== 'string' || !spec.operators.includes(operator)) return null;
    const values = Array.isArray(node['values']) ? node['values'] : [];
    const cls = operatorClass(operator);
    return {
      kind: 'condition',
      id: nextId(),
      field: spec.key,
      operator,
      value: cls === 'single' ? scalarText(node['value'], spec.type) : cls === 'range' ? scalarText(values[0], spec.type) : '',
      value2: cls === 'range' ? scalarText(values[1], spec.type) : '',
      list: cls === 'list' ? values.map((v) => scalarText(v, spec.type)) : [],
    };
  };
  const converted = convert(wire, 1);
  if (converted === null) return emptyGroup();
  return converted.kind === 'group' ? converted : { ...emptyGroup(), children: [converted] };
}

// ---- The address. ----

/** Rows per page the person can choose. */
export const PAGE_SIZES: readonly number[] = [25, 50, 100, 250, 500];
export const DEFAULT_PAGE_SIZE = 50;
const MAX_FILTER_PARAM = 8_000;

/** The view of the screen: what the address holds, so a search can be shared and reloaded. */
export interface TextView {
  readonly source: string | null;
  readonly filter: WireNode | null;
  readonly columns: readonly string[] | null;
  readonly sort: readonly SortKey[];
  readonly size: number;
  readonly page: number;
  /** The saved filter the view came from. */
  readonly saved: number | null;
}

export const DEFAULT_VIEW: TextView = { source: null, filter: null, columns: null, sort: [], size: DEFAULT_PAGE_SIZE, page: 1, saved: null };

function whole(value: string | null): number | null {
  const n = Number(value);
  return value !== null && /^\d+$/.test(value) && Number.isSafeInteger(n) && n >= 1 ? n : null;
}

function nameOk(value: string): boolean {
  return /^[a-z][a-z0-9_]{0,63}$/.test(value);
}

/** The sort keys of `field:asc,other:desc`; a key that is not valid is left out. */
export function parseSort(text: string | null): readonly SortKey[] {
  if (text === null || text === '') return [];
  const keys: SortKey[] = [];
  for (const part of text.split(',')) {
    const [field = '', direction = 'asc'] = part.split(':');
    if (nameOk(field) && (direction === 'asc' || direction === 'desc') && !keys.some((k) => k.field === field)) {
      keys.push({ field, direction });
    }
  }
  return keys.slice(0, 3);
}

export function sortText(sort: readonly SortKey[]): string {
  return sort.map((k) => `${k.field}:${k.direction}`).join(',');
}

/** The view an address describes; anything not valid is left out, never an error. */
export function parseView(params: URLSearchParams): TextView {
  const size = whole(params.get('size'));
  const columns = (params.get('cols') ?? '').split(',').filter(nameOk);
  let filter: WireNode | null = null;
  const raw = params.get('f');
  if (raw !== null && raw.length <= MAX_FILTER_PARAM) {
    try {
      const parsed: unknown = JSON.parse(raw);
      filter = isRecord(parsed) ? (parsed as unknown as WireNode) : null;
    } catch {
      filter = null;
    }
  }
  const source = params.get('source');
  return {
    source: source !== null && nameOk(source) ? source : null,
    filter,
    columns: columns.length === 0 ? null : [...new Set(columns)],
    sort: parseSort(params.get('sort')),
    size: size !== null && PAGE_SIZES.includes(size) ? size : DEFAULT_PAGE_SIZE,
    page: whole(params.get('page')) ?? 1,
    saved: whole(params.get('saved')),
  };
}

/** The address of a view: what differs from the default only. */
export function viewParams(view: TextView): URLSearchParams {
  const params = new URLSearchParams();
  if (view.source !== null) params.set('source', view.source);
  if (view.filter !== null) params.set('f', JSON.stringify(view.filter));
  if (view.columns !== null) params.set('cols', view.columns.join(','));
  if (view.sort.length > 0) params.set('sort', sortText(view.sort));
  if (view.size !== DEFAULT_PAGE_SIZE) params.set('size', String(view.size));
  if (view.page > 1) params.set('page', String(view.page));
  if (view.saved !== null) params.set('saved', String(view.saved));
  return params;
}

/** The sort after a click on the header of `field`: ascending, descending, none; Shift keeps the other keys. */
export function nextSort(sort: readonly SortKey[], field: string, additive: boolean, max: number): readonly SortKey[] {
  const current = sort.find((k) => k.field === field);
  const step: SortKey | null = current === undefined ? { field, direction: 'asc' } : current.direction === 'asc' ? { field, direction: 'desc' } : null;
  if (!additive) return step === null ? [] : [step];
  if (current !== undefined) {
    return sort.flatMap((k) => (k.field !== field ? [k] : step === null ? [] : [step]));
  }
  return sort.length >= max ? sort : [...sort, ...(step === null ? [] : [step])];
}

// ---- The columns. ----

/** The columns to show: the ones in the address, else the remembered ones, else the default; only fields the source has. */
export function effectiveColumns(
  source: CatalogSource,
  chosen: readonly string[] | null,
  remembered: readonly string[] | null,
): readonly string[] {
  const known = new Set(source.fields.filter((f) => f.selectable).map((f) => f.key));
  for (const candidate of [chosen, remembered]) {
    const columns = (candidate ?? []).filter((key) => known.has(key));
    if (columns.length > 0) return columns;
  }
  return source.defaultColumns.filter((key) => known.has(key));
}

/** Moves a column one place; the order of the others is kept. */
export function moveColumn(columns: readonly string[], key: string, by: -1 | 1): readonly string[] {
  const index = columns.indexOf(key);
  const target = index + by;
  if (index < 0 || target < 0 || target >= columns.length) return columns;
  const next = [...columns];
  next[index] = columns[target] ?? key;
  next[target] = key;
  return next;
}

// ---- The summary in words. ----

/** The words of the summary line, already translated. */
export interface SummaryWords {
  readonly field: (key: string) => string;
  readonly operator: (operator: string) => string;
  readonly and: string;
  readonly or: string;
  readonly not: string;
  readonly nothing: string;
}

function summaryValue(node: DraftCondition): string {
  const cls = operatorClass(node.operator);
  if (cls === 'none') return '';
  const quote = (text: string) => `“${text}”`;
  if (cls === 'range') return ` ${quote(node.value)} – ${quote(node.value2)}`;
  if (cls === 'list') return ` ${node.list.filter((v) => v.trim() !== '').map(quote).join(', ')}`;
  return ` ${quote(node.value)}`;
}

/** The filter in one line: `(station is “KWBC”) and not (class is “A” or …)`. */
export function summarize(root: DraftGroup, words: SummaryWords): string {
  const walk = (node: DraftNode, top: boolean): string | null => {
    if (node.kind === 'condition') {
      return `${words.field(node.field)} ${words.operator(node.operator)}${summaryValue(node)}`;
    }
    const parts = node.children.map((child) => walk(child, false)).filter((part): part is string => part !== null);
    if (parts.length === 0) return null;
    const joined = parts.join(` ${node.op === 'and' ? words.and : words.or} `);
    const wrapped = parts.length > 1 || node.not ? (top && !node.not ? joined : `(${joined})`) : joined;
    return node.not ? `${words.not} ${wrapped}` : wrapped;
  };
  return walk(root, true) ?? words.nothing;
}

/** Whether the node is a condition. */
export function isCondition(node: DraftNode): node is DraftCondition {
  return node.kind === 'condition';
}
