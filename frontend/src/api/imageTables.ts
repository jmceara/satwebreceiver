// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The colour tables of the image operations (task 103): the built-in catalog with the origin and licence of each
 * table, the tables the operator imported, and their import and removal. The shapes are those of
 * `crates/swr-api/src/image_tables.rs`.
 */
import type { ApiClient, RequestOptions } from './client';

/** What a table is for: a lookup table (gray to gray), a colour map or a gradient (gray to colour). */
export type TableKind = 'lut' | 'colormap' | 'gradient';
export const TABLE_KINDS: readonly TableKind[] = ['lut', 'colormap', 'gradient'];

/** How an imported file is read. */
export type TableFormat = 'text' | 'goestools' | 'png-strip';

export interface TableRange {
  readonly min: number;
  readonly max: number;
}

/** Where a built-in table comes from and under which licence it may be used. */
export interface TableCredit {
  readonly source: string;
  readonly author: string;
  readonly license: string;
  readonly url: string;
  readonly note: string;
}

export interface BuiltinTable {
  /** Equals the option of the `preset` parameter of the operation of the same kind. */
  readonly id: string;
  readonly kind: TableKind;
  readonly title: string;
  readonly description: string;
  readonly unit: string;
  readonly range: TableRange | null;
  readonly transparent: boolean;
  readonly credit: TableCredit;
}

export interface ImportedTable {
  readonly id: string;
  readonly kind: TableKind;
  readonly name: string;
  readonly unit: string;
  /** The table as the operations read it: the value of the `custom` parameter. */
  readonly definition: string;
  readonly entries: number;
  readonly range: TableRange | null;
  readonly transparent: boolean;
  readonly format: TableFormat;
  readonly createdAt: string;
}

export interface TableLimits {
  /** Largest file the server reads, in bytes. */
  readonly maxBytes: number;
  /** Most pixels of a PNG strip. */
  readonly maxStrip: number;
  /** Most imported tables kept. */
  readonly maxImported: number;
  readonly maxTextBytes: number;
  readonly maxName: number;
}

/** `GET /api/v1/image-tables`. */
export interface ImageTables {
  readonly builtin: readonly BuiltinTable[];
  readonly imported: readonly ImportedTable[];
  readonly limits: TableLimits;
}

/** The body of `POST /api/v1/image-tables`. */
export interface TableImport {
  readonly kind: TableKind;
  readonly name: string;
  readonly format: TableFormat;
  /** The text of the file, for a text format. */
  readonly data?: string;
  /** The bytes of the file in standard base64, for a PNG strip. */
  readonly dataBase64?: string;
  /** The unit of a gradient whose file gives none. */
  readonly unit?: string;
  /** The values of the first and last pixel of a PNG strip gradient (both or none). */
  readonly min?: number;
  readonly max?: number;
}

type Json = Readonly<Record<string, unknown>>;

function isObject(value: unknown): value is Json {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

const isText = (value: unknown): value is string => typeof value === 'string';
const isCount = (value: unknown): value is number => typeof value === 'number' && Number.isInteger(value) && value >= 0;
const isKind = (value: unknown): value is TableKind => value === 'lut' || value === 'colormap' || value === 'gradient';
const isNumber = (value: unknown): value is number => typeof value === 'number' && Number.isFinite(value);

function isRange(value: unknown): value is TableRange | null {
  return value === null || (isObject(value) && isNumber(value['min']) && isNumber(value['max']));
}

function isCredit(value: unknown): value is TableCredit {
  return (
    isObject(value) &&
    isText(value['source']) &&
    isText(value['author']) &&
    isText(value['license']) &&
    isText(value['url']) &&
    isText(value['note'])
  );
}

function isBuiltin(value: unknown): value is BuiltinTable {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isKind(value['kind']) &&
    isText(value['title']) &&
    isText(value['description']) &&
    isText(value['unit']) &&
    isRange(value['range']) &&
    typeof value['transparent'] === 'boolean' &&
    isCredit(value['credit'])
  );
}

export function isImportedTable(value: unknown): value is ImportedTable {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isKind(value['kind']) &&
    isText(value['name']) &&
    isText(value['unit']) &&
    isText(value['definition']) &&
    isCount(value['entries']) &&
    isRange(value['range']) &&
    typeof value['transparent'] === 'boolean' &&
    (value['format'] === 'text' || value['format'] === 'goestools' || value['format'] === 'png-strip') &&
    isText(value['createdAt'])
  );
}

function isLimits(value: unknown): value is TableLimits {
  return (
    isObject(value) &&
    isCount(value['maxBytes']) &&
    isCount(value['maxStrip']) &&
    isCount(value['maxImported']) &&
    isCount(value['maxTextBytes']) &&
    isCount(value['maxName'])
  );
}

export function isImageTables(value: unknown): value is ImageTables {
  return (
    isObject(value) &&
    Array.isArray(value['builtin']) &&
    value['builtin'].every(isBuiltin) &&
    Array.isArray(value['imported']) &&
    value['imported'].every(isImportedTable) &&
    isLimits(value['limits'])
  );
}

/** `POST /api/v1/image-tables`: the tables the file made (a Goestools file with several gradients makes several). */
export interface ImportedTables {
  readonly items: readonly ImportedTable[];
}

export function isImportedTables(value: unknown): value is ImportedTables {
  return isObject(value) && Array.isArray(value['items']) && value['items'].every(isImportedTable);
}

type Options = Pick<RequestOptions, 'signal' | 'timeoutMs'>;

/** `GET /api/v1/image-tables`. */
export function fetchImageTables(client: Pick<ApiClient, 'request'>, options?: Options): Promise<ImageTables> {
  return client.request('/api/v1/image-tables', isImageTables, options);
}

/**
 * `POST /api/v1/image-tables`. `image.invalid_table` (400) says in its `fields` what is wrong with the file,
 * `image.table_exists` (409) that the name is taken, `image.too_many_tables` that the most tables are kept.
 */
export function importImageTable(client: Pick<ApiClient, 'request'>, table: TableImport, options?: Options): Promise<ImportedTables> {
  return client.request('/api/v1/image-tables', isImportedTables, { ...options, method: 'POST', body: table });
}

const isNothing = (value: unknown): value is null => value === null;

/** `DELETE /api/v1/image-tables/{id}`: `204`; `image.table_not_found` (404) when it is already gone. */
export function deleteImageTable(client: Pick<ApiClient, 'request'>, id: string, options?: Options): Promise<null> {
  return client.request(`/api/v1/image-tables/${encodeURIComponent(id)}`, isNothing, { ...options, method: 'DELETE' });
}
