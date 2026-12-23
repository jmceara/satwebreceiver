// SPDX-License-Identifier: GPL-3.0-or-later

import { History, SearchX } from 'lucide-react';
import { useCallback, useEffect, useMemo } from 'react';
import { Link, useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Pager } from '../../components/Pager';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { ReceptionDetailPage } from './ReceptionDetail';
import { ReceptionExport } from './ReceptionExport';
import { ReceptionFilters } from './ReceptionFilters';
import { ReceptionTable } from './ReceptionTable';
import { activeFilterCount, parseView, type ReceptionView, viewParams } from './receptionHistory';
import { type ReceptionServices, useNow, useReceptionFacets, useReceptionList } from './useReceptionHistory';

const APPLICATION_SERVICES: ReceptionServices = { api, socket };
const PIPELINES_PATH = '/pipeline-manager';

function ReceptionListPage({ services }: { readonly services: ReceptionServices }) {
  const { t, formatNumber } = useI18n();
  const [params, setParams] = useSearchParams();
  const view = useMemo(() => parseView(params), [params]);
  const facets = useReceptionFacets(services);
  const state = useReceptionList(services, view);
  const hasRunning = state.status === 'ready' && state.list.items.some((reception) => reception.inProgress);
  const now = useNow(hasRunning);

  const navigate = useCallback(
    (next: ReceptionView, replace = false) => {
      setParams(viewParams(next), { replace });
    },
    [setParams],
  );

  const total = state.status === 'ready' ? state.list.total : 0;
  const pageCount = Math.max(1, Math.ceil(total / view.size));
  // A page past the end (the filters changed, or the address was edited) goes to the last one.
  const pastTheEnd = state.status === 'ready' && total > 0 && view.page > pageCount;
  useEffect(() => {
    if (pastTheEnd) navigate({ ...view, page: pageCount }, true);
  }, [pastTheEnd, pageCount, navigate, view]);

  const header = <PageHeader title={t('modules.receptionHistory')} subtitle={t('receptionHistory.intro')} />;
  if (state.status === 'loading') {
    return (
      <>
        {header}
        <LoadingIndicator />
      </>
    );
  }
  if (state.status === 'error') {
    return (
      <>
        {header}
        <ErrorBlock error={state.error} onRetry={state.reload} />
      </>
    );
  }

  const { list } = state;
  const filtered = activeFilterCount(view) > 0;
  const nothingRecorded = list.total === 0 && !filtered;
  // The address of a detail keeps the list the person came from: its filters, sort and page.
  const detailTo = (id: string) => `?${viewParams(view, { id }).toString()}`;
  return (
    <>
      {header}
      <Card>
        <CardBody>
          {nothingRecorded ? (
            <EmptyState
              icon={History}
              title={t('receptionHistory.emptyTitle')}
              action={
                <Link className="button button-secondary" to={PIPELINES_PATH}>
                  {t('receptionHistory.emptyAction')}
                </Link>
              }
            >
              {t('receptionHistory.emptyText')}
            </EmptyState>
          ) : (
            <>
              <ReceptionFilters view={view} facets={facets} onChange={navigate} />
              {list.total === 0 ? (
                <EmptyState
                  icon={SearchX}
                  title={t('receptionHistory.noMatchTitle')}
                  action={
                    <Button
                      variant="secondary"
                      onClick={() => {
                        navigate({ ...view, page: 1, satellite: null, pipeline: null, end: null, from: null, to: null });
                      }}
                    >
                      {t('receptionHistory.filters.clear')}
                    </Button>
                  }
                >
                  {t('receptionHistory.noMatchText')}
                </EmptyState>
              ) : (
                <>
                  <p className="reception-count" aria-live="polite">
                    {t('receptionHistory.total', { count: list.total })}
                    {state.refreshing && <span className="visually-hidden"> {t('receptionHistory.refreshing')}</span>}
                  </p>
                  <ReceptionExport view={view} total={list.total} />
                  <ReceptionTable
                    items={list.items}
                    now={now + state.clockOffset}
                    order={view.order}
                    onReverse={() => {
                      navigate({ ...view, order: view.order === 'desc' ? 'asc' : 'desc', page: 1 });
                    }}
                    detailTo={detailTo}
                  />
                  <Pager
                    page={Math.min(view.page, pageCount)}
                    pageCount={pageCount}
                    onPage={(page) => {
                      navigate({ ...view, page });
                    }}
                  />
                  <span className="visually-hidden">{formatNumber(list.total)}</span>
                </>
              )}
            </>
          )}
        </CardBody>
      </Card>
    </>
  );
}

/**
 * Reception History: the receptions the station recorded, as a table paged, filtered and sorted on the
 * server, and the detail of one (`?id=`). The view is in the address, so back, forward and reload keep it
 * and a copied address opens the same view. With nothing recorded it says so; it never shows an example.
 */
export function ReceptionHistoryPage({ services = APPLICATION_SERVICES }: { readonly services?: ReceptionServices }) {
  const [params] = useSearchParams();
  const id = params.get('id');
  const back = useMemo(() => {
    const rest = new URLSearchParams(params);
    rest.delete('id');
    const text = rest.toString();
    return text === '' ? '?' : `?${text}`;
  }, [params]);
  return id === null ? <ReceptionListPage services={services} /> : <ReceptionDetailPage services={services} id={id} backTo={back} />;
}
