// SPDX-License-Identifier: GPL-3.0-or-later

import { Download, Pause, Play, ScrollText, SearchX, Trash2 } from 'lucide-react';
import { useCallback, useMemo, useState } from 'react';

import { api, socket } from '../../api';
import { LOGS_BUNDLE_PATH, LOGS_EXPORT_MAX_BYTES, logsExportUrl } from '../../api/logs';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Pager } from '../../components/Pager';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { useCan } from '../../app/permissions';
import { formatBytes } from '../../components/bytes';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { LogFilters } from './LogFilters';
import { LogList } from './LogList';
import { BUNDLE_ENTRIES, EMPTY_VIEW, filterOf, type LogView, PAGE_SIZE, utcFromLocal } from './logsModel';
import { type LogServices, useLiveLogs, useLogHistory } from './useLogs';

const APPLICATION_SERVICES: LogServices = { api, socket };
const TABS_PREFIX = 'logs';
type TabId = 'live' | 'history';

function LiveView({ services, view, onChange }: { readonly services: LogServices; readonly view: LogView; readonly onChange: (view: LogView) => void }) {
  const { t, formatNumber } = useI18n();
  const canSeeSecurity = useCan('logs.security');
  const [paused, setPaused] = useState(false);
  const filter = useMemo(() => filterOf(view), [view]);
  const live = useLiveLogs(services, filter, paused);
  return (
    <>
      <LogFilters view={view} onChange={onChange} hidden={canSeeSecurity ? [] : ['Security']} />
      <div className="logs-toolbar">
        <Button
          variant={paused ? 'primary' : 'secondary'}
          size="small"
          onClick={() => {
            setPaused((value) => !value);
          }}
        >
          <Icon icon={paused ? Play : Pause} />
          {t(paused ? 'logs.live.resume' : 'logs.live.pause')}
        </Button>
        <Button variant="ghost" size="small" onClick={live.clear} disabled={live.entries.length === 0}>
          <Icon icon={Trash2} />
          {t('logs.live.clear')}
        </Button>
        <span className="logs-count" aria-live="polite">
          {t('logs.live.shown', { count: live.entries.length })}
        </span>
      </div>
      {live.refused && <Alert tone="error" title={t('logs.live.refusedTitle')}>{t('logs.live.refusedText')}</Alert>}
      {live.offline && <Alert tone="attention" title={t('logs.live.offlineTitle')}>{t('logs.live.offlineText')}</Alert>}
      {paused && (
        <Alert tone="info" title={t('logs.live.pausedTitle')}>
          {t('logs.live.pausedText', { count: formatNumber(live.missedWhilePaused) })}
        </Alert>
      )}
      {(live.skipped > 0 || live.droppedMessages > 0) && (
        <Alert tone="attention" title={t('logs.live.lostTitle')}>
          {t('logs.live.lostText', { skipped: formatNumber(live.skipped), dropped: formatNumber(live.droppedMessages) })}
        </Alert>
      )}
      {live.entries.length === 0 ? (
        <EmptyState icon={ScrollText} title={t('logs.live.emptyTitle')}>
          {t('logs.live.emptyText')}
        </EmptyState>
      ) : (
        <LogList entries={live.entries} label={t('logs.live.listLabel')} />
      )}
    </>
  );
}

function HistoryView({ services, view, onChange }: { readonly services: LogServices; readonly view: LogView; readonly onChange: (view: LogView) => void }) {
  const { t, formatNumber } = useI18n();
  const canSeeSecurity = useCan('logs.security');
  const [range, setRange] = useState({ from: '', to: '' });
  const [page, setPage] = useState(1);
  const from = utcFromLocal(range.from) ?? undefined;
  const to = utcFromLocal(range.to) ?? undefined;
  const query = useMemo(
    () => ({ ...filterOf(view), from, to, offset: (page - 1) * PAGE_SIZE, limit: PAGE_SIZE }),
    [view, from, to, page],
  );
  const state = useLogHistory(services, query);
  const change = useCallback(
    (next: LogView) => {
      setPage(1);
      onChange(next);
    },
    [onChange],
  );
  const total = state.data?.total ?? 0;
  const pageCount = Math.max(1, Math.ceil(total / PAGE_SIZE));
  const exportQuery = { ...filterOf(view), from, to };
  return (
    <>
      <LogFilters
        view={view}
        onChange={change}
        hidden={canSeeSecurity ? [] : ['Security']}
        range={{
          ...range,
          onChange: (next) => {
            setPage(1);
            setRange(next);
          },
        }}
      />
      {state.status === 'error' && <ErrorBlock error={state.error} onRetry={state.reload} />}
      {state.status === 'loading' && state.data === null && <LoadingIndicator />}
      {state.data !== null && (
        <>
          <p className="logs-count" aria-live="polite">
            {t('logs.history.total', { count: state.data.total })}
          </p>
          {!state.data.complete && (
            <Alert tone="attention" title={t('logs.history.incompleteTitle')}>
              {t('logs.history.incompleteText')}
            </Alert>
          )}
          {state.data.source === 'memory' && (
            <Alert tone="info" title={t('logs.history.memoryTitle')}>
              {t('logs.history.memoryText')}
            </Alert>
          )}
          {state.data.entries.length === 0 ? (
            <EmptyState icon={SearchX} title={t('logs.history.emptyTitle')}>
              {t('logs.history.emptyText')}
            </EmptyState>
          ) : (
            <>
              <LogList entries={state.data.entries} label={t('logs.history.listLabel')} />
              <Pager page={page} pageCount={pageCount} onPage={setPage} />
            </>
          )}
        </>
      )}
      <section className="logs-save" aria-labelledby="logs-save-title">
        <h3 id="logs-save-title">{t('logs.save.title')}</h3>
        <p className="logs-note">{t('logs.save.note', { size: formatBytes(LOGS_EXPORT_MAX_BYTES, formatNumber), entries: formatNumber(BUNDLE_ENTRIES) })}</p>
        <div className="logs-save-actions">
          <a className="button button-secondary" href={logsExportUrl(exportQuery, 'text')} download>
            <Icon icon={Download} />
            {t('logs.save.text')}
          </a>
          <a className="button button-secondary" href={logsExportUrl(exportQuery, 'jsonl')} download>
            <Icon icon={Download} />
            {t('logs.save.jsonl')}
          </a>
          <a className="button button-secondary" href={LOGS_BUNDLE_PATH} download>
            <Icon icon={Download} />
            {t('logs.save.bundle')}
          </a>
        </div>
      </section>
    </>
  );
}

/**
 * Logs (task 156): the log of the application followed live and read back from its files, with
 * filters by category and level, a search, an export and the diagnostic bundle. Times are UTC. The
 * server leaves out what the reader may not see and what is secret; nothing here is a sample.
 */
export function LogsPage({ services = APPLICATION_SERVICES }: { readonly services?: LogServices }) {
  const { t } = useI18n();
  const [tab, setTab] = useState<TabId>('live');
  // One filter for both views: what is looked for live is what is looked for back in time.
  const [view, setView] = useState<LogView>(EMPTY_VIEW);
  return (
    <>
      <PageHeader title={t('modules.logs')} subtitle={t('logs.intro')} />
      <Card>
        <CardHeader title={t('logs.views')} level={2} />
        <CardBody>
          <Tabs
            label={t('logs.tabs.label')}
            idPrefix={TABS_PREFIX}
            items={[
              { id: 'live', label: t('logs.tabs.live') },
              { id: 'history', label: t('logs.tabs.history') },
            ]}
            selected={tab}
            onSelect={(id) => {
              setTab(id === 'history' ? 'history' : 'live');
            }}
          />
          <TabPanel idPrefix={TABS_PREFIX} id="live" selected={tab === 'live'}>
            {tab === 'live' && <LiveView services={services} view={view} onChange={setView} />}
          </TabPanel>
          <TabPanel idPrefix={TABS_PREFIX} id="history" selected={tab === 'history'}>
            {tab === 'history' && <HistoryView services={services} view={view} onChange={setView} />}
          </TabPanel>
        </CardBody>
      </Card>
    </>
  );
}
