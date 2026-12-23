// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The two-dimensional false colour tables (tasks 105 and 253): the built-in ones with their credit, the ones the
 * operator imported, and their import and removal. The shapes are those of `crates/swr-api/src/image_tables2d.rs`.
 */
import type { ApiClient, RequestOptions } from './client';

export interface Table2dCredit {
  readonly source: string;
  readonly author: string;
  readonly license: string;
  readonly url: string;
  readonly note: string;
}

export interface BuiltinTable2d {
  readonly id: string;
  readonly title: string;
  /** The curve of the rows it is meant to be used with; empty when it has none. */
  readonly curve: string;
  /** The curve of the columns it is meant to be used with; empty when it has none (task 380). */
  readonly columnCurve: string;
  readonly credit: Table2dCredit;
}

export interface ImportedTable2d {
  readonly id: string;
  readonly title: string;
  readonly hasCurve: boolean;
}

/** `GET /api/v1/image-tables-2d`. */
export interface Tables2d {
  readonly builtin: readonly BuiltinTable2d[];
  readonly imported: readonly ImportedTable2d[];
  readonly maxTables: number;
  readonly maxPngBytes: number;
}

/** The body of `POST /api/v1/image-tables-2d`. */
export interface Table2dImport {
  readonly id: string;
  readonly title: string;
  /** The table, a PNG of 256 x 256 pixels, in standard base64. */
  readonly tablePngBase64: string;
  /** The curve of the rows, a PNG of 256 x 1 pixels, in standard base64. */
  readonly curvePngBase64?: string;
  /** Replaces an imported table with the same identifier. */
  readonly replace?: boolean;
}

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const isText = (value: unknown): value is string => typeof value === 'string';
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && value >= 0;

function isCredit(value: unknown): value is Table2dCredit {
  return (
    isObject(value) &&
    isText(value['source']) &&
    isText(value['author']) &&
    isText(value['license']) &&
    isText(value['url']) &&
    isText(value['note'])
  );
}

function isBuiltin(value: unknown): value is BuiltinTable2d {
  return isObject(value) && isText(value['id']) && isText(value['title']) && isText(value['curve']) && isText(value['columnCurve']) && isCredit(value['credit']);
}

export function isImportedTable2d(value: unknown): value is ImportedTable2d {
  return isObject(value) && isText(value['id']) && isText(value['title']) && typeof value['hasCurve'] === 'boolean';
}

export function isTables2d(value: unknown): value is Tables2d {
  return (
    isObject(value) &&
    Array.isArray(value['builtin']) &&
    value['builtin'].every(isBuiltin) &&
    Array.isArray(value['imported']) &&
    value['imported'].every(isImportedTable2d) &&
    isCount(value['maxTables']) &&
    isCount(value['maxPngBytes'])
  );
}

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;

/** `GET /api/v1/image-tables-2d`. */
export function fetchTables2d(client: Pick<ApiClient, 'request'>, options?: Options): Promise<Tables2d> {
  return client.request('/api/v1/image-tables-2d', isTables2d, options);
}

/**
 * `POST /api/v1/image-tables-2d`. `image.invalid_table` (400) says in its `fields` what is wrong with a PNG,
 * `image.table_exists` (409) that the identifier is taken, `image.table_library_full` (409) that the most tables are kept.
 */
export function importTable2d(client: Pick<ApiClient, 'request'>, table: Table2dImport, options?: Options): Promise<ImportedTable2d> {
  return client.request('/api/v1/image-tables-2d', isImportedTable2d, { ...options, method: 'POST', body: table });
}

const isNothing = (value: unknown): value is null => value === null;

/** `DELETE /api/v1/image-tables-2d/{id}`: `204`; `image.table_not_found` (404) when it is already gone. */
export function deleteTable2d(client: Pick<ApiClient, 'request'>, id: string, options?: Options): Promise<null> {
  return client.request(`/api/v1/image-tables-2d/${encodeURIComponent(id)}`, isNothing, { ...options, method: 'DELETE' });
}
