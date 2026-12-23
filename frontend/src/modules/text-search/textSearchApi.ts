// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from '../../api/client';
import { ApiClientError, CLIENT_ERROR_CODES } from '../../api/errors';
import { isApiErrorBody } from '../../api/guards';

/**
 * The client of the text search API (task 378, `docs/modules/swr-api.md#text-search-api-task-378`):
 * the types of its answers, the guards that check them, and the calls. The calls go through the
 * generic `request` of the API client, so the session, the time limit, the cancellation and the error
 * presentation are the ones of every other screen. The export is the only exception: it is a POST
 * whose answer is a file, so it has its own `fetch`.
 */

export type FieldType = 'text' | 'integer' | 'decimal' | 'datetime' | 'enum' | 'boolean';
const FIELD_TYPES: readonly string[] = ['text', 'integer', 'decimal', 'datetime', 'enum', 'boolean'];

/** One field of a source as the catalogue describes it. */
export interface CatalogField {
  readonly key: string;
  readonly labelKey: string;
  readonly type: FieldType;
  /** The values of an enumeration. */
  readonly values: readonly string[];
  readonly filterable: boolean;
  readonly sortable: boolean;
  readonly selectable: boolean;
  readonly defaultColumn: boolean;
  readonly operators: readonly string[];
}

export interface CatalogSource {
  readonly key: string;
  readonly title: string;
  readonly titleKey: string;
  readonly recordCount: number;
  readonly recordCountApproximate: boolean;
  readonly oldestAt: string | null;
  readonly newestAt: string | null;
  readonly defaultColumns: readonly string[];
  readonly fields: readonly CatalogField[];
}

export interface CatalogLimits {
  readonly maxDepth: number;
  readonly maxConditions: number;
  readonly maxInValues: number;
  readonly maxValueBytes: number;
  readonly defaultPageSize: number;
  readonly maxPageSize: number;
  readonly maxSortKeys: number;
  readonly maxOffset: number;
  readonly queryTimeoutMs: number;
  readonly cellChars: number;
  readonly savedFiltersPerUser: number;
  readonly exportMaxRows: number;
}

export interface TextCatalog {
  readonly sources: readonly CatalogSource[];
  readonly exportFormats: readonly string[];
  readonly limits: CatalogLimits;
}

export type CellValue = string | number | boolean | null;

export interface QueryColumn {
  readonly key: string;
  readonly type: FieldType;
}

export interface ResultRow {
  readonly id: number;
  readonly values: Readonly<Record<string, CellValue>>;
  /** The columns whose text the server cut at `cellChars`. */
  readonly cut: readonly string[];
}

export interface QueryResult {
  readonly source: string;
  readonly columns: readonly QueryColumn[];
  readonly rows: readonly ResultRow[];
  readonly page: number;
  readonly pageSize: number;
  readonly hasMore: boolean;
  readonly total: number | null;
  readonly totalApproximate: boolean;
  readonly sourceRows: number | null;
  readonly elapsedMs: number;
}

export interface TextRecord {
  readonly source: string;
  readonly id: number;
  readonly fields: Readonly<Record<string, CellValue>>;
  readonly fileId: string | null;
}

export interface SortKey {
  readonly field: string;
  readonly direction: 'asc' | 'desc';
}

/** A filter as the API takes it: a group (`op`, `children`) or a condition. */
export type WireNode = WireGroup | WireCondition;
export interface WireGroup {
  readonly op: 'and' | 'or';
  readonly not?: boolean;
  readonly children: readonly WireNode[];
}
export interface WireCondition {
  readonly field: string;
  readonly operator: string;
  readonly value?: string | number | boolean;
  readonly values?: readonly (string | number | boolean)[];
}

/** The body of a search, of a saved filter and (with `format`) of an export. */
export interface SearchBody {
  readonly source: string;
  readonly filter?: WireNode;
  readonly columns?: readonly string[];
  readonly sort?: readonly SortKey[];
  readonly page?: number;
  readonly pageSize?: number;
  readonly includeTotal?: boolean;
}

export interface SavedDefinition {
  readonly filter: WireNode | null;
  readonly columns: readonly string[] | null;
  readonly sort: readonly SortKey[];
  readonly pageSize: number | null;
}

export interface SavedFilter {
  readonly id: number;
  readonly name: string;
  readonly source: string;
  readonly definition: SavedDefinition;
  readonly createdAt: string;
  readonly updatedAt: string;
}

export interface SavedFilterBody {
  readonly name: string;
  readonly source: string;
  readonly filter?: WireNode | undefined;
  readonly columns?: readonly string[] | undefined;
  readonly sort?: readonly SortKey[] | undefined;
  readonly pageSize?: number | undefined;
}

/** What the download of an export reports. */
export interface ExportResult {
  readonly blob: Blob;
  readonly fileName: string;
  readonly rows: number | null;
  readonly truncated: boolean;
}

// ---- Guards. ----

type Json = Record<string, unknown>;
const isObject = (value: unknown): value is Json => typeof value === 'object' && value !== null && !Array.isArray(value);
const isText = (value: unknown): value is string => typeof value === 'string';
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const isCountOrNull = (value: unknown): value is number | null => value === null || isCount(value);
const isTextList = (value: unknown): value is string[] => Array.isArray(value) && value.every(isText);
const isCell = (value: unknown): value is CellValue =>
  value === null || isText(value) || typeof value === 'boolean' || (typeof value === 'number' && Number.isFinite(value));
const isFieldType = (value: unknown): value is FieldType => isText(value) && FIELD_TYPES.includes(value);

function isCatalogField(value: unknown): value is CatalogField {
  return (
    isObject(value) &&
    isText(value['key']) &&
    isText(value['labelKey']) &&
    isFieldType(value['type']) &&
    (value['values'] === undefined || isTextList(value['values'])) &&
    typeof value['filterable'] === 'boolean' &&
    typeof value['sortable'] === 'boolean' &&
    typeof value['selectable'] === 'boolean' &&
    typeof value['defaultColumn'] === 'boolean' &&
    isTextList(value['operators'])
  );
}

function isCatalogSource(value: unknown): value is CatalogSource {
  return (
    isObject(value) &&
    isText(value['key']) &&
    isText(value['title']) &&
    isText(value['titleKey']) &&
    isCount(value['recordCount']) &&
    typeof value['recordCountApproximate'] === 'boolean' &&
    isTextOrNull(value['oldestAt']) &&
    isTextOrNull(value['newestAt']) &&
    isTextList(value['defaultColumns']) &&
    Array.isArray(value['fields']) &&
    value['fields'].every(isCatalogField)
  );
}

const LIMIT_KEYS = [
  'maxDepth',
  'maxConditions',
  'maxInValues',
  'maxValueBytes',
  'defaultPageSize',
  'maxPageSize',
  'maxSortKeys',
  'maxOffset',
  'queryTimeoutMs',
  'cellChars',
  'savedFiltersPerUser',
  'exportMaxRows',
] as const;

export function isTextCatalog(value: unknown): value is TextCatalog {
  return (
    isObject(value) &&
    Array.isArray(value['sources']) &&
    value['sources'].every(isCatalogSource) &&
    isTextList(value['exportFormats']) &&
    isObject(value['limits']) &&
    LIMIT_KEYS.every((key) => isCount((value['limits'] as Json)[key]))
  );
}

/** The catalogue answer with the optional `values` of a field made explicit. */
function normalizeCatalog(catalog: TextCatalog): TextCatalog {
  return {
    ...catalog,
    sources: catalog.sources.map((source) => ({
      ...source,
      fields: source.fields.map((field) => ({ ...field, values: (field as { values?: readonly string[] }).values ?? [] })),
    })),
  };
}

function isRow(value: unknown): value is { id: number; values: Json; cut?: string[] } {
  return (
    isObject(value) &&
    isCount(value['id']) &&
    isObject(value['values']) &&
    Object.values(value['values']).every(isCell) &&
    (value['cut'] === undefined || isTextList(value['cut']))
  );
}

export function isQueryResult(value: unknown): value is QueryResult {
  return (
    isObject(value) &&
    isText(value['source']) &&
    Array.isArray(value['columns']) &&
    value['columns'].every((c) => isObject(c) && isText(c['key']) && isFieldType(c['type'])) &&
    Array.isArray(value['rows']) &&
    value['rows'].every(isRow) &&
    isCount(value['page']) &&
    isCount(value['pageSize']) &&
    typeof value['hasMore'] === 'boolean' &&
    isCountOrNull(value['total']) &&
    typeof value['totalApproximate'] === 'boolean' &&
    (value['sourceRows'] === null || value['sourceRows'] === undefined || isCount(value['sourceRows'])) &&
    isCount(value['elapsedMs'])
  );
}

function normalizeResult(value: QueryResult): QueryResult {
  return {
    ...value,
    sourceRows: value.sourceRows ?? null,
    rows: value.rows.map((row) => ({ ...row, cut: (row as { cut?: readonly string[] }).cut ?? [] })),
  };
}

export function isTextRecord(value: unknown): value is TextRecord {
  return (
    isObject(value) &&
    isText(value['source']) &&
    isCount(value['id']) &&
    isObject(value['fields']) &&
    Object.values(value['fields']).every(isCell) &&
    isTextOrNull(value['fileId'])
  );
}

const isSortKeys = (value: unknown): value is SortKey[] =>
  Array.isArray(value) &&
  value.every((k) => isObject(k) && isText(k['field']) && (k['direction'] === 'asc' || k['direction'] === 'desc'));

function isSavedFilter(value: unknown): value is SavedFilter {
  if (!isObject(value) || !isObject(value['definition'])) return false;
  const definition = value['definition'];
  return (
    isCount(value['id']) &&
    isText(value['name']) &&
    isText(value['source']) &&
    isText(value['createdAt']) &&
    isText(value['updatedAt']) &&
    (definition['filter'] === null || isObject(definition['filter'])) &&
    (definition['columns'] === null || isTextList(definition['columns'])) &&
    (definition['sort'] === null || isSortKeys(definition['sort'])) &&
    (definition['pageSize'] === null || isCount(definition['pageSize']))
  );
}

function normalizeSaved(value: SavedFilter): SavedFilter {
  const definition = value.definition as unknown as Json;
  return {
    ...value,
    definition: {
      filter: (definition['filter'] ?? null) as WireNode | null,
      columns: (definition['columns'] ?? null) as string[] | null,
      sort: (definition['sort'] ?? []) as SortKey[],
      pageSize: (definition['pageSize'] ?? null) as number | null,
    },
  };
}

const isSavedList = (value: unknown): value is { filters: SavedFilter[] } =>
  isObject(value) && Array.isArray(value['filters']) && value['filters'].every(isSavedFilter);
const isNothing = (value: unknown): value is null => value === null;

// ---- The calls. ----

type Options = { readonly signal?: AbortSignal; readonly timeoutMs?: number };

/** What the screen needs from the application. */
export interface TextSearchApi {
  readonly getCatalog: (options?: Options) => Promise<TextCatalog>;
  readonly query: (body: SearchBody, options?: Options) => Promise<QueryResult>;
  readonly getRecord: (source: string, id: number, options?: Options) => Promise<TextRecord>;
  readonly listSaved: (options?: Options) => Promise<readonly SavedFilter[]>;
  readonly createSaved: (body: SavedFilterBody, options?: Options) => Promise<SavedFilter>;
  readonly updateSaved: (id: number, body: SavedFilterBody, options?: Options) => Promise<SavedFilter>;
  readonly deleteSaved: (id: number, options?: Options) => Promise<null>;
  readonly exportSearch: (
    body: SearchBody & { readonly format: string },
    options?: Options,
  ) => Promise<ExportResult>;
}

const PATH = '/api/v1/text-search';
/** A long export is allowed more than the default time limit. */
const EXPORT_TIMEOUT_MS = 600_000;

/** The file name of a `Content-Disposition: attachment; filename="…"` header. */
export function attachmentName(header: string | null, fallback: string): string {
  const match = header === null ? null : /filename="([^"\r\n]+)"/.exec(header);
  const name = match?.[1];
  return name === undefined || name.includes('/') || name.includes('\\') ? fallback : name;
}

export function createTextSearchApi(client: Pick<ApiClient, 'request'>, fetchFn: typeof fetch = (...args) => fetch(...args)): TextSearchApi {
  return {
    getCatalog: async (options) => normalizeCatalog(await client.request(`${PATH}/catalog`, isTextCatalog, options)),
    query: async (body, options) =>
      normalizeResult(await client.request(`${PATH}/query`, isQueryResult, { ...options, method: 'POST', body })),
    getRecord: (source, id, options) =>
      client.request(`${PATH}/${encodeURIComponent(source)}/${String(id)}`, isTextRecord, options),
    listSaved: async (options) =>
      (await client.request(`${PATH}/filters`, isSavedList, options)).filters.map(normalizeSaved),
    createSaved: async (body, options) =>
      normalizeSaved(await client.request(`${PATH}/filters`, isSavedFilter, { ...options, method: 'POST', body })),
    updateSaved: async (id, body, options) =>
      normalizeSaved(
        await client.request(`${PATH}/filters/${String(id)}`, isSavedFilter, { ...options, method: 'PUT', body }),
      ),
    deleteSaved: (id, options) =>
      client.request(`${PATH}/filters/${String(id)}`, isNothing, { ...options, method: 'DELETE' }),
    exportSearch: async (body, options) => {
      const controller = new AbortController();
      const timer = setTimeout(() => {
        controller.abort();
      }, options?.timeoutMs ?? EXPORT_TIMEOUT_MS);
      options?.signal?.addEventListener('abort', () => {
        controller.abort();
      });
      try {
        let response: Response;
        try {
          response = await fetchFn(`${PATH}/export`, {
            method: 'POST',
            headers: { 'Content-Type': 'application/json', Accept: '*/*' },
            body: JSON.stringify(body),
            cache: 'no-store',
            credentials: 'same-origin',
            signal: controller.signal,
          });
        } catch (cause) {
          const aborted = options?.signal?.aborted === true;
          throw new ApiClientError({
            kind: aborted ? 'aborted' : 'network',
            code: aborted ? CLIENT_ERROR_CODES.aborted : CLIENT_ERROR_CODES.network,
            message: 'The export could not be requested.',
            status: null,
            cause,
          });
        }
        if (!response.ok) {
          let parsed: unknown = null;
          try {
            parsed = JSON.parse(await response.text());
          } catch {
            parsed = null;
          }
          if (isApiErrorBody(parsed)) {
            throw new ApiClientError({
              kind: 'api',
              code: parsed.error.code,
              message: parsed.error.message,
              status: response.status,
              errorClass: parsed.error.class,
              requestId: parsed.error.requestId,
              fields: parsed.error.fields ?? [],
            });
          }
          throw new ApiClientError({
            kind: 'malformed',
            code: CLIENT_ERROR_CODES.unexpected,
            message: 'The server answered with an unexpected error.',
            status: response.status,
          });
        }
        let blob: Blob;
        try {
          blob = await response.blob();
        } catch (cause) {
          throw new ApiClientError({
            kind: 'network',
            code: CLIENT_ERROR_CODES.network,
            message: 'The export was interrupted.',
            status: null,
            cause,
          });
        }
        const rows = Number(response.headers.get('X-Export-Rows'));
        return {
          blob,
          fileName: attachmentName(response.headers.get('Content-Disposition'), `swr-text-${body.source}.${body.format}`),
          rows: Number.isSafeInteger(rows) && response.headers.get('X-Export-Rows') !== null ? rows : null,
          truncated: response.headers.get('X-Export-Truncated') === 'true',
        };
      } finally {
        clearTimeout(timer);
      }
    },
  };
}
