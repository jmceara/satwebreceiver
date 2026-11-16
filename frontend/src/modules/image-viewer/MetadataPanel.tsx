// SPDX-License-Identifier: GPL-3.0-or-later

import { Check, Copy, FileText, History, X } from 'lucide-react';
import { useCallback, useEffect, useId, useMemo, useRef, useState, type KeyboardEvent } from 'react';

import type { ApiClient } from '../../api/client';
import type { HistoryEntry, ProductMetadata } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { MISSING_VALUE } from '../../components/Value';
import { formatBytes } from '../../components/bytes';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { type MetadataRow, type MetadataSection, filterSections, historyDetail } from './metadataModel';

/** What the panel needs from the API. */
export type MetadataApi = Pick<ApiClient, 'getProductMetadata' | 'getProductHistory'>;

/** Entries a page of the history asks for. */
const HISTORY_PAGE = 50;
const PREFIX = 'viewer-metadata';

interface PanelProps {
  readonly id: string;
  readonly api: MetadataApi;
}

/** Writes `text` to the clipboard; whether it worked. */
async function copyText(text: string): Promise<boolean> {
  try {
    await navigator.clipboard.writeText(text);
    return true;
  } catch {
    return false;
  }
}

function RowValue({ row, onCopy, copied }: { readonly row: MetadataRow; readonly onCopy: (row: MetadataRow) => void; readonly copied: boolean }) {
  const { t } = useI18n();
  return (
    <div className="metadata-row">
      <dt>{row.label}</dt>
      <dd>
        {row.value === null ? (
          <span className="value value-missing" role="img" aria-label={t('values.missing')}>
            {MISSING_VALUE}
          </span>
        ) : (
          <>
            <span className="value metadata-value">{row.value}</span>
            {row.marks.map((mark) => (
              <span key={mark} className="value-mark">
                {t(`viewer.metadata.mark.${mark}`)}
              </span>
            ))}
            <IconButton
              className="metadata-copy"
              label={t('viewer.metadata.copy', { name: row.label })}
              onClick={() => {
                onCopy(row);
              }}
            >
              <Icon icon={copied ? Check : Copy} />
            </IconButton>
          </>
        )}
      </dd>
    </div>
  );
}

/** The metadata tab: sections of what is recorded about the product, searchable, each value copyable. */
function MetadataTab({ id, api }: PanelProps) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const load = useCallback((signal: AbortSignal) => api.getProductMetadata(id, { signal }), [api, id]);
  const request = useRequest(load);
  const [filter, setFilter] = useState('');
  const [copied, setCopied] = useState<{ readonly key: string; readonly ok: boolean } | null>(null);
  const timer = useRef<number | undefined>(undefined);
  useEffect(
    () => () => {
      window.clearTimeout(timer.current);
    },
    [],
  );
  const metadata = request.data;
  const sections = useMemo<readonly MetadataSection[]>(
    () => (metadata === null ? [] : buildSections(metadata, t, formatNumber, (value) => formatDateTime(new Date(value), 'utc'))),
    [metadata, t, formatNumber, formatDateTime],
  );
  const shown = useMemo(() => filterSections(sections, filter), [sections, filter]);

  if (metadata === null) {
    return request.status === 'error' ? <ErrorBlock error={request.error} onRetry={request.reload} /> : <LoadingIndicator />;
  }
  const copy = (row: MetadataRow) => {
    if (row.value === null) return;
    void copyText(row.value).then((ok) => {
      setCopied({ key: row.key, ok });
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => {
        setCopied(null);
      }, 2500);
    });
  };
  return (
    <div className="metadata-body">
      <Input
        type="search"
        className="metadata-filter"
        aria-label={t('viewer.metadata.filter')}
        placeholder={t('viewer.metadata.filter')}
        value={filter}
        onChange={(event) => {
          setFilter(event.target.value);
        }}
      />
      <p className="visually-hidden" role="status">
        {copied === null
          ? ''
          : copied.ok
            ? t('viewer.metadata.copied')
            : t('viewer.metadata.copyFailed')}
      </p>
      {shown.length === 0 ? (
        <EmptyState icon={FileText} title={t('viewer.metadata.noMatch')}>
          {t('viewer.metadata.noMatchText')}
        </EmptyState>
      ) : (
        shown.map((section) => (
          <section key={section.id} className="metadata-section" aria-labelledby={`${PREFIX}-h-${section.id}`}>
            <h3 id={`${PREFIX}-h-${section.id}`} className="metadata-heading">
              {section.title}
              <Badge dot={false}>{formatNumber(section.rows.length)}</Badge>
            </h3>
            {section.rows.length === 0 ? (
              <p className="metadata-empty">{section.empty}</p>
            ) : (
              <dl className="metadata-list">
                {section.rows.map((row) => (
                  <RowValue key={row.key} row={row} onCopy={copy} copied={copied?.ok === true && copied.key === row.key} />
                ))}
              </dl>
            )}
          </section>
        ))
      )}
    </div>
  );
}

/** The sections of the answer: titles and labels are translated, header names and values are shown as stored. */
function buildSections(
  m: ProductMetadata,
  t: ReturnType<typeof useI18n>['t'],
  formatNumber: (value: number) => string,
  formatTime: (value: string) => string,
): readonly MetadataSection[] {
  const text = (value: string | null): string | null => value;
  const row = (key: string, label: string, value: string | null, marks: MetadataRow['marks'] = []): MetadataRow => ({
    key,
    label,
    value,
    marks,
  });
  const p = m.product;
  const dimensions = p.widthPx !== null && p.heightPx !== null ? `${formatNumber(p.widthPx)} × ${formatNumber(p.heightPx)} px` : null;
  return [
    {
      id: 'product',
      title: t('viewer.metadata.section.product'),
      empty: '',
      rows: [
        row('p.satellite', t('viewer.info.satellite'), text(p.satellite)),
        row('p.channel', t('viewer.info.channel'), text(p.channel)),
        row('p.region', t('viewer.info.region'), text(p.region)),
        row('p.type', t('viewer.info.productType'), p.productType),
        row('p.time', t('viewer.info.dateTime'), formatTime(p.time), p.timeFromReception ? ['fallback'] : []),
        row('p.dimensions', t('viewer.info.dimensions'), dimensions),
        row('p.depth', t('viewer.info.bitDepth'), p.bitDepth === null ? null : t('viewer.info.bits', { count: formatNumber(p.bitDepth) })),
        row('p.status', t('viewer.info.status'), t(`gallery.status.${p.status}`)),
      ],
    },
    {
      id: 'file',
      title: t('viewer.metadata.section.file'),
      empty: '',
      rows: [
        row('f.format', t('viewer.info.format'), m.file.format === null ? null : m.file.format.toUpperCase()),
        row('f.size', t('viewer.info.size'), formatBytes(m.file.sizeBytes, formatNumber)),
        row('f.algorithm', t('viewer.metadata.checksumAlgorithm'), m.file.checksumAlgorithm),
        row('f.checksum', t('viewer.metadata.checksum'), m.file.checksum),
        row('f.path', t('viewer.metadata.path'), m.file.path),
        row('f.stored', t('viewer.metadata.storedAt'), formatTime(m.file.storedAt)),
      ],
    },
    {
      id: 'reception',
      title: t('viewer.metadata.section.reception'),
      empty: '',
      rows: [
        row('r.reception', t('viewer.metadata.receptionId'), m.reception.reception),
        row('r.status', t('viewer.info.status'), t(`gallery.status.${m.reception.status}`)),
        row('r.plugin', t('viewer.metadata.plugin'), m.reception.plugin),
      ],
    },
    {
      id: 'headers',
      title: t('viewer.metadata.section.headers'),
      empty: t('viewer.metadata.noHeaders'),
      // The names are shown as stored, never translated.
      rows: m.sourceHeaders.map((header, index) =>
        row(
          `h.${String(index)}`,
          header.name,
          header.value,
          [...(header.truncated ? (['truncated'] as const) : []), ...(header.replaced ? (['replaced'] as const) : [])],
        ),
      ),
    },
    {
      id: 'derived',
      title: t('viewer.metadata.section.derived'),
      empty: t('viewer.metadata.noDerived'),
      rows: m.derivedVersions.map((derived, index) =>
        row(`d.${String(index)}`, derived.kind, `${formatBytes(derived.sizeBytes, formatNumber)}, ${formatTime(derived.createdAt)}`),
      ),
    },
  ];
}

/** One entry of the timeline. */
function Entry({ entry }: { readonly entry: HistoryEntry }) {
  const { t, has, formatDateTime } = useI18n();
  const key = `viewer.metadata.history.type.${entry.type}`;
  // The set of types is open: a type this version does not know is shown as stored.
  const type = has(key) ? t(key as TranslationKey) : entry.type;
  const detail = historyDetail(entry, (status) => t(`gallery.status.${status}`));
  return (
    <li className="metadata-entry">
      <time dateTime={entry.time} className="value">
        {formatDateTime(new Date(entry.time), 'utc')}
      </time>
      <span className="metadata-entry-type">{type}</span>
      {detail.length > 0 && (
        <dl className="metadata-entry-detail">
          {detail.map(([name, value]) => (
            <div key={name} className="metadata-entry-field">
              <dt>{name}</dt>
              <dd className="value">{value}</dd>
            </div>
          ))}
        </dl>
      )}
    </li>
  );
}

/** The history tab: what happened to the product since its reception, newest first. */
function HistoryTab({ id, api }: PanelProps) {
  const { t, formatNumber } = useI18n();
  const [pages, setPages] = useState<{ readonly entries: readonly HistoryEntry[]; readonly total: number }>({ entries: [], total: 0 });
  const [offset, setOffset] = useState(0);
  const load = useCallback((signal: AbortSignal) => api.getProductHistory(id, { limit: HISTORY_PAGE, offset }, { signal }), [api, id, offset]);
  const request = useRequest(load);
  const page = request.status === 'success' ? request.data : null;
  const [seen, setSeen] = useState<unknown>(null);
  if (page !== null && seen !== page) {
    setSeen(page);
    setPages((current) => ({
      entries: page.offset === 0 ? page.items : [...current.entries, ...page.items.filter((item) => !current.entries.some((e) => e.seq === item.seq))],
      total: page.total,
    }));
  }
  if (request.status === 'error' && pages.entries.length === 0) return <ErrorBlock error={request.error} onRetry={request.reload} />;
  if (page === null && pages.entries.length === 0) return <LoadingIndicator />;
  if (pages.total === 0) {
    return (
      <EmptyState icon={History} title={t('viewer.metadata.history.emptyTitle')}>
        {t('viewer.metadata.history.emptyText')}
      </EmptyState>
    );
  }
  return (
    <div className="metadata-body">
      <p className="metadata-count">{t('viewer.metadata.history.count', { count: pages.total, shown: formatNumber(pages.entries.length) })}</p>
      <ol className="metadata-timeline" aria-label={t('viewer.metadata.history.list')}>
        {pages.entries.map((entry) => (
          <Entry key={entry.seq} entry={entry} />
        ))}
      </ol>
      {request.status === 'error' && <ErrorBlock error={request.error} onRetry={request.reload} />}
      {pages.entries.length < pages.total && (
        <Button
          size="small"
          disabled={request.status === 'loading'}
          onClick={() => {
            setOffset(pages.entries.length);
          }}
        >
          {t('viewer.metadata.history.more')}
        </Button>
      )}
    </div>
  );
}

/**
 * The metadata and history panel of the viewer (task 093): a button that opens a panel beside the
 * image (a bottom sheet on a narrow screen) with two tabs. Nothing is requested until it is opened.
 * Opening moves the focus to the panel title; Escape or the close button closes it and gives the
 * focus back to the button that opened it.
 */
export function MetadataPanel({ id, api }: PanelProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const [tab, setTab] = useState('metadata');
  const panelDomId = useId();
  const title = useRef<HTMLHeadingElement>(null);
  const opener = useRef<HTMLButtonElement>(null);
  const wasOpen = useRef(false);
  useEffect(() => {
    if (open) title.current?.focus();
    else if (wasOpen.current) opener.current?.focus();
    wasOpen.current = open;
  }, [open]);
  const onKeyDown = (event: KeyboardEvent<HTMLElement>) => {
    if (event.key === 'Escape') {
      event.stopPropagation();
      setOpen(false);
    }
  };
  return (
    <>
      <Button
        ref={opener}
        variant="secondary"
        aria-expanded={open}
        aria-controls={panelDomId}
        onClick={() => {
          setOpen(!open);
        }}
      >
        <Icon icon={FileText} />
        {open ? t('viewer.metadata.hide') : t('viewer.metadata.show')}
      </Button>
      {open && (
        <section id={panelDomId} className="metadata-panel" aria-labelledby={`${panelDomId}-title`} onKeyDown={onKeyDown}>
          <Card>
            <CardBody>
              <div className="metadata-head">
                <h2 id={`${panelDomId}-title`} ref={title} tabIndex={-1} className="card-title">
                  {t('viewer.metadata.title')}
                </h2>
                <IconButton
                  label={t('viewer.metadata.close')}
                  onClick={() => {
                    setOpen(false);
                  }}
                >
                  <Icon icon={X} />
                </IconButton>
              </div>
              <Tabs
                label={t('viewer.metadata.tabs')}
                idPrefix={PREFIX}
                selected={tab}
                onSelect={setTab}
                items={[
                  { id: 'metadata', label: t('viewer.metadata.tab.metadata'), icon: FileText },
                  { id: 'history', label: t('viewer.metadata.tab.history'), icon: History },
                ]}
              />
              <TabPanel idPrefix={PREFIX} id="metadata" selected={tab === 'metadata'}>
                {tab === 'metadata' && <MetadataTab id={id} api={api} />}
              </TabPanel>
              <TabPanel idPrefix={PREFIX} id="history" selected={tab === 'history'}>
                {tab === 'history' && <HistoryTab id={id} api={api} />}
              </TabPanel>
            </CardBody>
          </Card>
        </section>
      )}
    </>
  );
}
