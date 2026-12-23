// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, ArrowUpDown, Maximize2 } from 'lucide-react';
import { useState, type MouseEvent } from 'react';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { useFieldLabel } from './labels';
import type { CatalogSource, CellValue, QueryColumn, QueryResult, ResultRow, SortKey } from './textSearchApi';

/** Characters of a text cell shown before *Show more*. */
export const PREVIEW_CHARS = 120;

function TextCell({ text, cut, onOpen }: { readonly text: string; readonly cut: boolean; readonly onOpen: () => void }) {
  const { t } = useI18n();
  const [expanded, setExpanded] = useState(false);
  const long = text.length > PREVIEW_CHARS;
  if (!long && !cut) return <span className="ts-text">{text}</span>;
  return (
    <span className="ts-text">
      {expanded ? text : `${text.slice(0, PREVIEW_CHARS)}…`}{' '}
      {expanded && cut ? (
        <Button size="small" variant="ghost" onClick={onOpen}>
          {t('textSearch.table.openFull')}
        </Button>
      ) : (
        <Button
          size="small"
          variant="ghost"
          aria-expanded={expanded}
          onClick={() => {
            setExpanded((value) => !value);
          }}
        >
          {expanded ? t('textSearch.table.showLess') : t('textSearch.table.showMore')}
        </Button>
      )}
    </span>
  );
}

/** One cell by the type of its column: times in UTC, booleans as words, an unknown value as "—" (never zero or empty). */
function Cell({ column, value, cut, onOpen }: { readonly column: QueryColumn; readonly value: CellValue | undefined; readonly cut: boolean; readonly onOpen: () => void }) {
  const { t, formatDateTime } = useI18n();
  if (value === null || value === undefined) return <Value value={null} />;
  if (typeof value === 'boolean') return <span>{t(value ? 'textSearch.builder.yes' : 'textSearch.builder.no')}</span>;
  if (column.type === 'datetime' && typeof value === 'string') {
    const date = new Date(value);
    if (!Number.isNaN(date.getTime())) return <time dateTime={value}>{formatDateTime(date, 'utc')}</time>;
  }
  if (typeof value === 'string' && column.key === 'text') return <TextCell text={value} cut={cut} onOpen={onOpen} />;
  if (typeof value === 'string' && value.length > PREVIEW_CHARS) return <TextCell text={value} cut={cut} onOpen={onOpen} />;
  return <span>{String(value)}</span>;
}

interface ResultsTableProps {
  readonly source: CatalogSource;
  readonly result: QueryResult;
  readonly sort: readonly SortKey[];
  /** The page is being replaced by a newer answer. */
  readonly stale: boolean;
  readonly onSort: (field: string, additive: boolean) => void;
  readonly onOpen: (row: ResultRow) => void;
}

/**
 * The results table (task 379): real table semantics (a caption, `scope` headers, `aria-sort`), a sticky
 * header, headers that sort (a click; Shift adds a key up to three), long text cut with *Show more* and
 * a button on each row that opens the record. Reading is never blocked: while a newer page loads, this
 * one stays on screen and is marked as stale.
 */
export function ResultsTable({ source, result, sort, stale, onSort, onOpen }: ResultsTableProps) {
  const { t } = useI18n();
  const label = useFieldLabel();
  const specs = new Map(source.fields.map((f) => [f.key, f]));
  const sortOf = (key: string) => sort.findIndex((k) => k.field === key);
  const click = (key: string) => (event: MouseEvent<HTMLButtonElement>) => {
    onSort(key, event.shiftKey);
  };
  return (
    <div className="ts-table-wrap" aria-busy={stale}>
      <table className={stale ? 'ts-table stale' : 'ts-table'}>
        <caption className="visually-hidden">{t('textSearch.table.caption')}</caption>
        <thead>
          <tr>
            <th scope="col">
              <span className="visually-hidden">{t('textSearch.table.actions')}</span>
            </th>
            {result.columns.map((column) => {
              const spec = specs.get(column.key);
              const name = spec === undefined ? column.key : label(spec);
              const index = sortOf(column.key);
              const key = index < 0 ? undefined : sort[index];
              const ariaSort = key === undefined ? 'none' : key.direction === 'asc' ? 'ascending' : 'descending';
              return (
                <th key={column.key} scope="col" aria-sort={spec?.sortable === true ? ariaSort : undefined}>
                  {spec?.sortable === true ? (
                    <button type="button" className="ts-sort" onClick={click(column.key)} title={t('textSearch.table.sortHint')}>
                      {name}
                      <Icon icon={key === undefined ? ArrowUpDown : key.direction === 'asc' ? ArrowUp : ArrowDown} />
                      {sort.length > 1 && index >= 0 && <span className="ts-sort-order">{index + 1}</span>}
                    </button>
                  ) : (
                    name
                  )}
                </th>
              );
            })}
          </tr>
        </thead>
        <tbody>
          {result.rows.map((row) => (
            <tr key={row.id}>
              <td>
                <IconButton
                  label={t('textSearch.table.open', { id: row.id })}
                  onClick={() => {
                    onOpen(row);
                  }}
                >
                  <Icon icon={Maximize2} />
                </IconButton>
              </td>
              {result.columns.map((column) => (
                <td key={column.key} className={`ts-cell-${column.type}`}>
                  <Cell
                    column={column}
                    value={row.values[column.key]}
                    cut={row.cut.includes(column.key)}
                    onOpen={() => {
                      onOpen(row);
                    }}
                  />
                </td>
              ))}
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}
