// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronLeft, ChevronRight, Copy } from 'lucide-react';
import { useCallback, useState } from 'react';

import { useRequest } from '../../api/useRequest';
import { Button } from '../../components/Button';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { useFieldLabel } from './labels';
import type { CatalogSource, CellValue, TextRecord, TextSearchApi } from './textSearchApi';

interface RecordDetailProps {
  readonly api: Pick<TextSearchApi, 'getRecord'>;
  readonly source: CatalogSource;
  /** The identifiers of the rows of the page and the one open. */
  readonly ids: readonly number[];
  readonly index: number;
  readonly onIndex: (index: number) => void;
  readonly onClose: () => void;
}

function FieldValue({ type, value }: { readonly type: string; readonly value: CellValue | undefined }) {
  const { t, formatDateTime } = useI18n();
  if (value === null || value === undefined) return <Value value={null} />;
  if (typeof value === 'boolean') return <span>{t(value ? 'textSearch.builder.yes' : 'textSearch.builder.no')}</span>;
  if (type === 'datetime' && typeof value === 'string') {
    const date = new Date(value);
    if (!Number.isNaN(date.getTime())) return <time dateTime={value}>{formatDateTime(date, 'utc')}</time>;
  }
  return <span className="ts-mono">{String(value)}</span>;
}

function Body({ record, source }: { readonly record: TextRecord; readonly source: CatalogSource }) {
  const { t } = useI18n();
  const label = useFieldLabel();
  const [copied, setCopied] = useState<'idle' | 'done' | 'failed'>('idle');
  const text = record.fields['text'];
  const copy = () => {
    const write = typeof navigator === 'undefined' ? undefined : navigator.clipboard.writeText.bind(navigator.clipboard);
    if (write === undefined || typeof text !== 'string') {
      setCopied('failed');
      return;
    }
    write(text).then(
      () => {
        setCopied('done');
      },
      () => {
        setCopied('failed');
      },
    );
  };
  return (
    <>
      <dl className="ts-fields">
        {source.fields
          .filter((f) => f.key !== 'text' && f.key !== 'file_id')
          .map((field) => (
            <div key={field.key}>
              <dt>{label(field)}</dt>
              <dd>
                <FieldValue type={field.type} value={record.fields[field.key]} />
              </dd>
            </div>
          ))}
        {source.fields.some((f) => f.key === 'file_id') && (
          <div>
            <dt>{t('textSearch.detail.storedFile')}</dt>
            <dd>
              {record.fileId === null ? <span>{t('textSearch.detail.noFile')}</span> : <span className="ts-mono">{record.fileId}</span>}
            </dd>
          </div>
        )}
      </dl>
      <div className="ts-text-head">
        <h3 className="ts-text-title">{t('textSearch.detail.text')}</h3>
        <Button size="small" onClick={copy} disabled={typeof text !== 'string'}>
          <Icon icon={Copy} />
          {t('textSearch.detail.copy')}
        </Button>
        <span role="status" className="ts-copy-state">
          {copied === 'done' ? t('textSearch.detail.copied') : copied === 'failed' ? t('textSearch.detail.copyFailed') : ''}
        </span>
      </div>
      {typeof text === 'string' && text !== '' ? <pre className="ts-pre">{text}</pre> : <p>{t('textSearch.detail.noText')}</p>}
    </>
  );
}

/**
 * The detail of one record (task 379): every field and the whole text in a monospace block with a copy
 * button, and the previous and next record of the page. The record is read from the server when it
 * opens (the table holds text cut at a few hundred characters).
 */
export function RecordDetail({ api, source, ids, index, onIndex, onClose }: RecordDetailProps) {
  const { t } = useI18n();
  const id = ids[index];
  const load = useCallback((signal: AbortSignal) => api.getRecord(source.key, id ?? 0, { signal }), [api, source.key, id]);
  const request = useRequest(load);
  const current = request.data !== null && request.data.id === id ? request.data : null;
  return (
    <Modal
      open
      size="large"
      title={t('textSearch.detail.title', { id: id ?? 0 })}
      closeLabel={t('common.close')}
      onClose={onClose}
      footer={
        <>
          <Button
            disabled={index <= 0}
            onClick={() => {
              onIndex(index - 1);
            }}
          >
            <Icon icon={ChevronLeft} />
            {t('textSearch.detail.previous')}
          </Button>
          <Button
            disabled={index >= ids.length - 1}
            onClick={() => {
              onIndex(index + 1);
            }}
          >
            {t('textSearch.detail.next')}
            <Icon icon={ChevronRight} />
          </Button>
          <Button variant="primary" onClick={onClose}>
            {t('common.close')}
          </Button>
        </>
      }
    >
      {current !== null ? (
        <Body key={current.id} record={current} source={source} />
      ) : request.status === 'error' ? (
        <ErrorBlock error={request.error} onRetry={request.reload} />
      ) : (
        <LoadingIndicator />
      )}
    </Modal>
  );
}
