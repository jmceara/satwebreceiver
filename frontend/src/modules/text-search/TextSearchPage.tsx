// SPDX-License-Identifier: GPL-3.0-or-later

import { FileSearch, FilterX, RefreshCw, Search, SearchX } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';

import { api } from '../../api';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { StateBadge } from '../../components/StateBadge';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { ColumnChooser } from './ColumnChooser';
import { FilterBuilder, useOperatorLabel } from './FilterBuilder';
import {
  DEFAULT_VIEW,
  effectiveColumns,
  filterReducer,
  fromWire,
  nextSort,
  nodeAtPath,
  summarize,
  toWire,
  viewParams,
  parseView,
  type DraftGroup,
  type FilterAction,
  type Issue,
  type TextView,
} from './filterTree';
import { useFieldLabel, useSourceLabel } from './labels';
import { PageControls } from './PageControls';
import { RecordDetail } from './RecordDetail';
import { ResultsTable } from './ResultsTable';
import { SavedFilters } from './SavedFilters';
import { TextSearchExport } from './TextSearchExport';
import {
  createTextSearchApi,
  type CatalogSource,
  type SavedFilter,
  type SearchBody,
  type TextCatalog,
  type TextSearchApi,
} from './textSearchApi';

/** What the screen needs from the application. */
export interface TextSearchServices {
  readonly api: TextSearchApi;
}

const APPLICATION_SERVICES: TextSearchServices = { api: createTextSearchApi(api) };

/** How often the optional auto-refresh asks again. It is off until the person turns it on. */
export const AUTO_REFRESH_MS = 30_000;

const STORAGE_PREFIX = 'swr.textSearch.columns.';

function rememberedColumns(source: string): readonly string[] | null {
  try {
    const raw = window.localStorage.getItem(`${STORAGE_PREFIX}${source}`);
    const parsed: unknown = raw === null ? null : JSON.parse(raw);
    return Array.isArray(parsed) && parsed.every((c) => typeof c === 'string') ? parsed : null;
  } catch {
    return null;
  }
}

function remember(source: string, columns: readonly string[] | null): void {
  try {
    if (columns === null) window.localStorage.removeItem(`${STORAGE_PREFIX}${source}`);
    else window.localStorage.setItem(`${STORAGE_PREFIX}${source}`, JSON.stringify(columns));
  } catch {
    // A browser that keeps nothing still shows the columns the address holds.
  }
}

interface Draft {
  /** The applied filter and source this draft was made from. */
  readonly key: string;
  readonly root: DraftGroup;
  readonly issues: readonly Issue[];
}

function Screen({ catalog, services }: { readonly catalog: TextCatalog; readonly services: TextSearchServices }) {
  const i18n = useI18n();
  const { t, formatNumber, formatDateTime } = i18n;
  const sourceLabel = useSourceLabel();
  const fieldLabel = useFieldLabel();
  const operatorLabel = useOperatorLabel();
  const [params, setParams] = useSearchParams();
  const view = useMemo(() => parseView(params), [params]);
  const source: CatalogSource = catalog.sources.find((s) => s.key === view.source) ?? (catalog.sources[0] as CatalogSource);
  const { limits } = catalog;
  const columns = effectiveColumns(source, view.columns, rememberedColumns(source.key));
  const [openIndex, setOpenIndex] = useState<number | null>(null);
  const [auto, setAuto] = useState(false);

  const navigate = useCallback(
    (next: TextView, replace = false) => {
      setParams(viewParams(next), { replace });
    },
    [setParams],
  );
  const base: TextView = { ...view, source: source.key };

  // The builder edits a draft; the search applies it to the address. The draft starts again from the
  // address when the applied filter or the source changes (back, forward, a saved filter).
  const appliedKey = JSON.stringify([source.key, view.filter]);
  const [draft, setDraft] = useState<Draft>(() => ({ key: appliedKey, root: fromWire(view.filter, source), issues: [] }));
  let root = draft.root;
  if (draft.key !== appliedKey) {
    root = fromWire(view.filter, source);
    setDraft({ key: appliedKey, root, issues: [] });
  }
  const dispatch = useCallback((action: FilterAction) => {
    setDraft((current) => ({ ...current, root: filterReducer(current.root, action), issues: [] }));
  }, []);

  // The search is the address's view with the columns in effect; its text is the identity of the request.
  const searchKey = JSON.stringify({
    source: source.key,
    ...(view.filter === null ? {} : { filter: view.filter }),
    columns,
    sort: view.sort,
    page: view.page,
    pageSize: view.size,
    includeTotal: true,
  } satisfies SearchBody);
  const { query } = services.api;
  const load = useCallback((signal: AbortSignal) => query(JSON.parse(searchKey) as SearchBody, { signal }), [query, searchKey]);
  const request = useRequest(load);
  const { reload } = request;
  const result = request.data !== null && request.data.source === source.key ? request.data : null;

  useEffect(() => {
    if (!auto) return undefined;
    const timer = window.setInterval(() => {
      if (document.visibilityState !== 'hidden') reload();
    }, AUTO_REFRESH_MS);
    return () => {
      window.clearInterval(timer);
    };
  }, [auto, reload]);

  // A page past the end (the filter changed, or the address was edited) goes to the last one.
  const total = result?.total ?? null;
  const pageCount = total === null ? null : Math.max(1, Math.ceil(total / view.size));
  const lastReachable = Math.floor(limits.maxOffset / view.size) + 1;
  const pastTheEnd = result !== null && request.status !== 'loading' && pageCount !== null && view.page > pageCount;
  useEffect(() => {
    if (pastTheEnd) navigate({ ...view, source: source.key, page: pageCount }, true);
  }, [pastTheEnd, pageCount, navigate, view, source.key]);

  // Problems of the conditions: the ones found here, and the ones the server marks by the path of the fault.
  const failure = request.status === 'error' ? request.error : null;
  const problems: Record<string, string> = {};
  for (const issue of draft.issues) problems[issue.id] = t(`textSearch.issue.${issue.code}`);
  const failed = failure !== null && isApiClientError(failure) && failure.kind === 'api' && failure.status === 400 ? failure : null;
  if (failed !== null) {
    const presented = presentApiError(failed, i18n);
    for (const [path, message] of Object.entries(presented.fields)) {
      const id = nodeAtPath(root, path);
      if (id !== null) problems[id] ??= message;
    }
  }
  const busy = failure !== null && isApiClientError(failure) && failure.status === 429;

  const words = {
    field: (key: string) => {
      const spec = source.fields.find((f) => f.key === key);
      return spec === undefined ? key : fieldLabel(spec);
    },
    operator: operatorLabel,
    and: t('textSearch.summary.and'),
    or: t('textSearch.summary.or'),
    not: t('textSearch.summary.not'),
    nothing: t('textSearch.summary.nothing'),
  };

  const apply = () => {
    const { wire, issues } = toWire(root, source);
    if (issues.length > 0) {
      setDraft({ ...draft, root, issues });
      return;
    }
    navigate({ ...base, filter: wire ?? null, page: 1 });
    if (JSON.stringify(wire ?? null) === JSON.stringify(view.filter)) reload();
  };
  const clearAll = () => {
    dispatch({ type: 'clear' });
    navigate({ ...base, filter: null, page: 1 });
  };
  const loadSaved = (saved: SavedFilter) => {
    navigate({
      source: saved.source,
      filter: saved.definition.filter,
      columns: saved.definition.columns,
      sort: saved.definition.sort,
      size: saved.definition.pageSize ?? DEFAULT_VIEW.size,
      page: 1,
      saved: saved.id,
    });
  };
  const changeColumns = (next: readonly string[] | null) => {
    remember(source.key, next);
    navigate({ ...base, columns: next });
  };

  const sources = catalog.sources;
  const empty = source.recordCount === 0 && !source.recordCountApproximate;
  const rows = result?.rows ?? [];
  const exportBody: SearchBody = {
    source: source.key,
    ...(view.filter === null ? {} : { filter: view.filter }),
    columns,
    sort: view.sort,
  };

  return (
    <>
      <PageHeader title={t('modules.textSearch')} subtitle={t('textSearch.intro')} />
      <Card>
        <CardHeader
          title={t('textSearch.sourceTitle')}
          actions={
            <div className="ts-source">
              <label htmlFor="ts-source">{t('textSearch.sourceLabel')}</label>
              <Select
                id="ts-source"
                value={source.key}
                onChange={(event) => {
                  navigate({ ...DEFAULT_VIEW, source: event.target.value, size: view.size });
                }}
              >
                {sources.map((s) => (
                  <option key={s.key} value={s.key}>
                    {sourceLabel(s)}
                  </option>
                ))}
              </Select>
            </div>
          }
        />
        <CardBody>
          <p className="ts-source-info">
            {t(source.recordCountApproximate ? 'textSearch.sourceRecordsApprox' : 'textSearch.sourceRecords', { count: source.recordCount })}
            {source.oldestAt !== null && source.newestAt !== null &&
              ` ${t('textSearch.sourceRange', {
                from: formatDateTime(new Date(source.oldestAt), 'utc'),
                to: formatDateTime(new Date(source.newestAt), 'utc'),
              })}`}
          </p>
          <p className="field-help">{t('textSearch.bufferNote')}</p>
        </CardBody>
      </Card>

      {empty ? (
        <Card>
          <CardBody>
            <EmptyState icon={FileSearch} title={t('textSearch.emptyTitle', { source: sourceLabel(source) })}>
              {t('textSearch.emptyText')}
            </EmptyState>
          </CardBody>
        </Card>
      ) : (
        <>
          <Card>
            <CardHeader
              title={t('textSearch.filterTitle')}
              actions={
                <SavedFilters
                  api={services.api}
                  source={source.key}
                  selected={view.saved}
                  limit={limits.savedFiltersPerUser}
                  current={() => ({
                    ...(view.filter === null ? {} : { filter: view.filter }),
                    columns,
                    sort: view.sort,
                    pageSize: view.size,
                  })}
                  onLoad={loadSaved}
                  onSelect={(id) => {
                    navigate({ ...base, saved: id });
                  }}
                />
              }
            />
            <CardBody>
              <FilterBuilder root={root} dispatch={dispatch} source={source} limits={limits} problems={problems} />
              <p className="ts-summary" aria-live="polite">
                <strong>{t('textSearch.summary.label')}</strong> {summarize(root, words)}
              </p>
              <div className="ts-filter-actions">
                <Button variant="primary" onClick={apply}>
                  <Icon icon={Search} />
                  {t('textSearch.search')}
                </Button>
                <Button onClick={clearAll}>
                  <Icon icon={FilterX} />
                  {t('textSearch.clearAll')}
                </Button>
              </div>
            </CardBody>
          </Card>

          <Card>
            <CardHeader
              title={t('textSearch.resultsTitle')}
              actions={
                <div className="ts-toolbar">
                  <ColumnChooser
                    source={source}
                    columns={columns}
                    onChange={changeColumns}
                    onReset={() => {
                      changeColumns(null);
                    }}
                  />
                  <Button size="small" onClick={reload}>
                    <Icon icon={RefreshCw} />
                    {t('textSearch.refresh')}
                  </Button>
                  <Switch
                    label={t('textSearch.autoRefresh')}
                    checked={auto}
                    onChange={(event) => {
                      setAuto(event.target.checked);
                    }}
                  />
                </div>
              }
            />
            <CardBody>
              <TextSearchExport
                api={services.api}
                body={exportBody}
                formats={catalog.exportFormats}
                total={result === null ? null : result.total}
                limit={limits.exportMaxRows}
              />
              {failed !== null && (
                <Alert tone="error" title={t('textSearch.refused')}>
                  {presentApiError(failed, i18n).message} {t('textSearch.draftKept')}
                </Alert>
              )}
              {busy && (
                <Alert tone="attention" title={t('textSearch.busy')}>
                  {presentApiError(failure, i18n).message}{' '}
                  <Button size="small" onClick={reload}>
                    {t('errorBlock.retry')}
                  </Button>
                </Alert>
              )}
              {failure !== null && failed === null && !busy && <ErrorBlock error={failure} onRetry={reload} />}
              {result === null && failure === null && <LoadingIndicator />}
              {result !== null && (
                <>
                  <p className="ts-count" aria-live="polite">
                    {result.total !== null
                      ? t('textSearch.total', { count: result.total })
                      : t('textSearch.totalUnknown', { count: rows.length })}
                    {result.total === null && result.sourceRows !== null && ` ${t('textSearch.sourceHolds', { count: result.sourceRows })}`}{' '}
                    <span className="ts-elapsed">{t('textSearch.elapsed', { ms: formatNumber(result.elapsedMs) })}</span>
                    {request.status === 'loading' && <span className="visually-hidden"> {t('textSearch.refreshing')}</span>}
                  </p>
                  {rows.length === 0 ? (
                    <EmptyState icon={SearchX} title={t('textSearch.noMatchTitle')}>
                      {t('textSearch.noMatchText')}
                    </EmptyState>
                  ) : (
                    <ResultsTable
                      source={source}
                      result={result}
                      sort={view.sort}
                      stale={request.status === 'loading' || failure !== null}
                      onSort={(field, additive) => {
                        navigate({ ...base, sort: nextSort(view.sort, field, additive, limits.maxSortKeys), page: 1 });
                      }}
                      onOpen={(row) => {
                        setOpenIndex(rows.indexOf(row));
                      }}
                    />
                  )}
                  <PageControls
                    page={view.page}
                    size={view.size}
                    pageCount={pageCount}
                    hasMore={result.hasMore}
                    lastReachable={lastReachable}
                    onPage={(page) => {
                      navigate({ ...base, page });
                    }}
                    onSize={(size) => {
                      navigate({ ...base, size, page: 1 });
                    }}
                  />
                  {view.page >= lastReachable && result.hasMore && <p className="field-help">{t('textSearch.pageLimit')}</p>}
                </>
              )}
            </CardBody>
          </Card>
        </>
      )}
      {openIndex !== null && result !== null && rows[openIndex] !== undefined && (
        <RecordDetail
          api={services.api}
          source={source}
          ids={rows.map((row) => row.id)}
          index={openIndex}
          onIndex={setOpenIndex}
          onClose={() => {
            setOpenIndex(null);
          }}
        />
      )}
    </>
  );
}

/**
 * Text Search (task 379): the screen for searching the text the station received (EMWIN bulletins and
 * GOES DCS messages) with composite filters assembled from the fields the server describes, the columns
 * of the person's choice, a paged and sorted table, saved filters, export and the detail of a record. It
 * sits on the API of task 378 and reads every field, operator and limit from its catalogue. The view is
 * in the address, so a search can be shared and reloaded.
 */
export function TextSearchPage({ services = APPLICATION_SERVICES }: { readonly services?: TextSearchServices }) {
  const { t } = useI18n();
  const { getCatalog } = services.api;
  const load = useCallback((signal: AbortSignal) => getCatalog({ signal }), [getCatalog]);
  const request = useRequest(load);
  const header = <PageHeader title={t('modules.textSearch')} subtitle={t('textSearch.intro')} />;
  if (request.data === null) {
    if (request.status !== 'error') {
      return (
        <>
          {header}
          <LoadingIndicator />
        </>
      );
    }
    // The text index is off in this station: the API answers `501`, and the screen says so.
    if (isApiClientError(request.error) && request.error.status === 501) {
      return (
        <>
          {header}
          <EmptyState icon={FileSearch} title={t('textSearch.notImplementedTitle')} badge={<StateBadge state="Not Implemented" />}>
            {t('textSearch.notImplementedText')}
          </EmptyState>
        </>
      );
    }
    return (
      <>
        {header}
        <ErrorBlock error={request.error} onRetry={request.reload} />
      </>
    );
  }
  if (request.data.sources.length === 0) {
    return (
      <>
        {header}
        <EmptyState icon={FileSearch} title={t('textSearch.noSources')} />
      </>
    );
  }
  return <Screen catalog={request.data} services={services} />;
}

