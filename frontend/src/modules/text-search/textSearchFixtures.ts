// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  CatalogField,
  CatalogLimits,
  CatalogSource,
  FieldType,
  QueryResult,
  ResultRow,
  SavedFilter,
  TextCatalog,
  TextRecord,
} from './textSearchApi';

// Synthetic fixtures of the shape of the answers of `/api/v1/text-search` (the backend contract test is
// crates/swr-api/tests/text_search.rs); no real station data.

const TYPE_OPERATORS: Record<FieldType, readonly string[]> = {
  text: ['equals', 'not_equals', 'contains', 'starts_with', 'ends_with', 'in', 'not_in', 'is_empty', 'not_empty'],
  integer: ['equals', 'not_equals', 'greater', 'greater_or_equal', 'less', 'less_or_equal', 'between', 'in', 'not_in', 'is_empty', 'not_empty'],
  decimal: ['equals', 'not_equals', 'greater', 'greater_or_equal', 'less', 'less_or_equal', 'between', 'is_empty', 'not_empty'],
  datetime: ['equals', 'not_equals', 'greater', 'greater_or_equal', 'less', 'less_or_equal', 'between', 'is_empty', 'not_empty'],
  boolean: ['equals', 'not_equals', 'is_empty', 'not_empty'],
  enum: ['equals', 'not_equals', 'in', 'not_in', 'is_empty', 'not_empty'],
};

const BODY_OPERATORS = ['match', 'contains', 'starts_with', 'ends_with', 'is_empty', 'not_empty'];

function field(
  source: string,
  key: string,
  type: FieldType,
  options: { readonly sortable?: boolean; readonly values?: readonly string[]; readonly defaultColumn?: boolean } = {},
): CatalogField {
  return {
    key,
    labelKey: `textSearch.field.${source}.${key}`,
    type,
    values: options.values ?? [],
    filterable: true,
    sortable: options.sortable ?? true,
    selectable: true,
    defaultColumn: options.defaultColumn ?? false,
    operators: key === 'text' ? BODY_OPERATORS : TYPE_OPERATORS[type],
  };
}

const BULLETIN_DEFAULTS = ['received_at', 'issued_at', 'station', 'wmo_header', 'office', 'product', 'class', 'text'];
const DCS_DEFAULTS = ['received_at', 'address', 'spacecraft', 'channel', 'signal_dbm', 'data_rate', 'text'];

export const BULLETINS: CatalogSource = {
  key: 'bulletins',
  title: 'EMWIN bulletins',
  titleKey: 'textSearch.source.bulletins',
  recordCount: 1234,
  recordCountApproximate: false,
  oldestAt: '2026-12-01T00:00:00Z',
  newestAt: '2026-12-23T12:00:00Z',
  defaultColumns: BULLETIN_DEFAULTS,
  fields: [
    field('bulletins', 'id', 'integer'),
    field('bulletins', 'received_at', 'datetime', { defaultColumn: true }),
    field('bulletins', 'issued_at', 'datetime', { defaultColumn: true }),
    field('bulletins', 'satellite', 'text'),
    field('bulletins', 'station', 'text', { defaultColumn: true }),
    field('bulletins', 'wmo_header', 'text', { defaultColumn: true }),
    field('bulletins', 'office', 'text', { defaultColumn: true }),
    field('bulletins', 'product', 'text', { defaultColumn: true }),
    field('bulletins', 'class', 'text', { defaultColumn: true }),
    field('bulletins', 'tier', 'enum', { values: ['A', 'B', 'C', 'D'] }),
    field('bulletins', 'name', 'text'),
    field('bulletins', 'header', 'text', { sortable: false }),
    field('bulletins', 'size', 'integer'),
    field('bulletins', 'truncated', 'boolean'),
    field('bulletins', 'checksum', 'text', { sortable: false }),
    field('bulletins', 'file_id', 'text', { sortable: false }),
    field('bulletins', 'text', 'text', { sortable: false, defaultColumn: true }),
  ],
};

export const DCS: CatalogSource = {
  key: 'dcs',
  title: 'GOES DCS messages',
  titleKey: 'textSearch.source.dcs',
  recordCount: 0,
  recordCountApproximate: false,
  oldestAt: null,
  newestAt: null,
  defaultColumns: DCS_DEFAULTS,
  fields: [
    field('dcs', 'id', 'integer'),
    field('dcs', 'received_at', 'datetime', { defaultColumn: true }),
    field('dcs', 'address', 'text', { defaultColumn: true }),
    field('dcs', 'signal_dbm', 'decimal', { defaultColumn: true }),
    field('dcs', 'modulation', 'enum', { values: ['normal', 'high', 'low', 'unknown'] }),
    field('dcs', 'data_rate', 'integer', { defaultColumn: true }),
    field('dcs', 'channel', 'integer', { defaultColumn: true }),
    field('dcs', 'spacecraft', 'enum', { values: ['GOES-East', 'GOES-West', 'GOES-Central', 'GOES-Test'], defaultColumn: true }),
    field('dcs', 'crc_ok', 'boolean'),
    field('dcs', 'text', 'text', { sortable: false, defaultColumn: true }),
  ],
};

export const SOURCES: readonly CatalogSource[] = [BULLETINS, DCS];

export const LIMITS: CatalogLimits = {
  maxDepth: 5,
  maxConditions: 50,
  maxInValues: 200,
  maxValueBytes: 512,
  defaultPageSize: 50,
  maxPageSize: 500,
  maxSortKeys: 3,
  maxOffset: 50_000,
  queryTimeoutMs: 5_000,
  cellChars: 300,
  savedFiltersPerUser: 50,
  exportMaxRows: 100_000,
};

export const CATALOG: TextCatalog = { sources: SOURCES, exportFormats: ['csv', 'json'], limits: LIMITS };

export function bulletinRow(n: number, changes: Readonly<Record<string, string | number | boolean | null>> = {}, cut: readonly string[] = []): ResultRow {
  return {
    id: n,
    values: {
      received_at: `2026-12-23T${String(10 + (n % 10)).padStart(2, '0')}:00:00Z`,
      issued_at: `2026-12-23T${String(9 + (n % 10)).padStart(2, '0')}:45:00Z`,
      station: 'KWBC',
      wmo_header: 'FXUS61',
      office: 'KBOX',
      product: 'AFDBOX',
      class: 'text',
      text: `BULLETIN ${String(n)} body`,
      ...changes,
    },
    cut,
  };
}

export function resultOf(rows: readonly ResultRow[], changes: Partial<QueryResult> = {}): QueryResult {
  return {
    source: 'bulletins',
    columns: [
      { key: 'received_at', type: 'datetime' },
      { key: 'issued_at', type: 'datetime' },
      { key: 'station', type: 'text' },
      { key: 'wmo_header', type: 'text' },
      { key: 'office', type: 'text' },
      { key: 'product', type: 'text' },
      { key: 'class', type: 'text' },
      { key: 'text', type: 'text' },
    ],
    rows,
    page: 1,
    pageSize: 50,
    hasMore: false,
    total: rows.length,
    totalApproximate: false,
    sourceRows: null,
    elapsedMs: 12,
    ...changes,
  };
}

export function recordOf(id: number, text = `BULLETIN ${String(id)} body, whole`): TextRecord {
  return {
    source: 'bulletins',
    id,
    fields: {
      id,
      received_at: '2026-12-23T11:00:00Z',
      issued_at: '2026-12-23T10:45:00Z',
      satellite: '',
      station: 'KWBC',
      wmo_header: 'FXUS61',
      office: 'KBOX',
      product: 'AFDBOX',
      class: 'text',
      tier: 'A',
      name: 'A_FXUS61KBOX.TXT',
      header: 'FXUS61 KBOX 231045',
      size: text.length,
      truncated: false,
      checksum: 'abc123',
      file_id: 'A_FXUS61KBOX.TXT',
      text,
    },
    fileId: 'A_FXUS61KBOX.TXT',
  };
}

export function savedFilter(id: number, name: string, changes: Partial<SavedFilter> = {}): SavedFilter {
  return {
    id,
    name,
    source: 'bulletins',
    definition: {
      filter: { op: 'and', children: [{ field: 'station', operator: 'equals', value: 'KWBC' }] },
      columns: ['received_at', 'station', 'text'],
      sort: [{ field: 'received_at', direction: 'desc' }],
      pageSize: 100,
    },
    createdAt: '2026-12-20T10:00:00Z',
    updatedAt: '2026-12-20T10:00:00Z',
    ...changes,
  };
}
