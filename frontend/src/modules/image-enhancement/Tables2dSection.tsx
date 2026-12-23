// SPDX-License-Identifier: GPL-3.0-or-later

import { Trash2, Upload } from 'lucide-react';
import { useCallback, useId, useState, type SubmitEvent } from 'react';

import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { ImportedTable2d, Table2dImport, Tables2d } from '../../api/imageTables2d';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { formatBytes } from '../../components/bytes';
import { useI18n } from '../../i18n/useI18n';
import { readAsBase64 } from './readFile';
import { isWebAddress } from './TablePicker';

/** What the two-dimensional table section needs from the application. */
export interface Table2dServices {
  readonly list: (options?: { readonly signal?: AbortSignal }) => Promise<Tables2d>;
  readonly importTable: (table: Table2dImport) => Promise<ImportedTable2d>;
  readonly deleteTable: (id: string) => Promise<null>;
}

const MAX_ID = 48;
const MAX_TITLE = 80;
const ID_PATTERN = /^[a-z0-9]+(-[a-z0-9]+)*$/;

type Outcome =
  | { readonly status: 'idle' }
  | { readonly status: 'sending' }
  | { readonly status: 'done'; readonly title: string }
  | { readonly status: 'error'; readonly error: unknown };

interface FormProps {
  readonly tables: Tables2d;
  readonly services: Table2dServices;
  readonly onImported: () => void;
}

function ImportForm({ tables, services, onImported }: FormProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const [id, setId] = useState('');
  const [title, setTitle] = useState('');
  const [replace, setReplace] = useState(false);
  const [tableFile, setTableFile] = useState<File | null>(null);
  const [curveFile, setCurveFile] = useState<File | null>(null);
  const [problem, setProblem] = useState<string | null>(null);
  const [outcome, setOutcome] = useState<Outcome>({ status: 'idle' });
  const [fileKey, setFileKey] = useState(0);
  const formId = useId();
  const reasonId = useId();

  let reason: string | null = null;
  if (id === '') reason = t('imageEnhancement.tables2d.import.reasonId');
  else if (id.length > MAX_ID || !ID_PATTERN.test(id)) reason = t('imageEnhancement.tables2d.import.reasonIdForm', { max: MAX_ID });
  else if (title.trim() === '') reason = t('imageEnhancement.tables2d.import.reasonTitle');
  else if (tableFile === null) reason = problem ?? t('imageEnhancement.tables2d.import.reasonTable');
  const sending = outcome.status === 'sending';

  const choose = (chosen: File | null, set: (file: File | null) => void) => {
    setOutcome({ status: 'idle' });
    if (chosen !== null && chosen.size > tables.maxPngBytes) {
      set(null);
      setFileKey((value) => value + 1);
      setProblem(
        t('imageEnhancement.tables2d.import.fileTooBig', {
          size: formatBytes(chosen.size, formatNumber),
          max: formatBytes(tables.maxPngBytes, formatNumber),
        }),
      );
      return;
    }
    setProblem(null);
    set(chosen);
  };

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (reason !== null || tableFile === null || sending) return;
    setOutcome({ status: 'sending' });
    const send = async () => {
      let body: Table2dImport;
      try {
        const tablePngBase64 = await readAsBase64(tableFile);
        body = {
          id,
          title: title.trim(),
          tablePngBase64,
          ...(curveFile === null ? {} : { curvePngBase64: await readAsBase64(curveFile) }),
          ...(replace ? { replace: true } : {}),
        };
      } catch {
        setOutcome({ status: 'idle' });
        setProblem(t('imageEnhancement.tables2d.import.readFailed'));
        return;
      }
      try {
        const result = await services.importTable(body);
        setOutcome({ status: 'done', title: result.title });
        setId('');
        setTitle('');
        setReplace(false);
        setTableFile(null);
        setCurveFile(null);
        setFileKey((value) => value + 1);
        onImported();
      } catch (error: unknown) {
        setOutcome({ status: 'error', error });
      }
    };
    void send();
  };

  let detail: string | null = null;
  if (outcome.status === 'error' && isApiClientError(outcome.error) && outcome.error.code === 'image.invalid_table') {
    detail = outcome.error.fields[0]?.message ?? null;
  }

  return (
    <form className="enhance-tables-form" onSubmit={submit} aria-labelledby={`${formId}-title`} noValidate>
      <h4 id={`${formId}-title`} className="enhance-tables-subtitle">
        {t('imageEnhancement.tables2d.import.title')}
      </h4>
      <p className="enhance-note">
        {t('imageEnhancement.tables2d.import.limits', {
          size: formatBytes(tables.maxPngBytes, formatNumber),
          count: formatNumber(tables.maxTables),
        })}
      </p>
      <div className="enhance-tables-fields">
        <Field label={t('imageEnhancement.tables2d.import.id')} required help={t('imageEnhancement.tables2d.import.idHelp')}>
          {(control) => (
            <Input
              id={control.id}
              aria-describedby={control['aria-describedby']}
              required
              maxLength={MAX_ID}
              autoComplete="off"
              value={id}
              onChange={(event) => {
                setId(event.target.value);
              }}
            />
          )}
        </Field>
        <Field label={t('imageEnhancement.tables2d.import.name')} required>
          {(control) => (
            <Input
              id={control.id}
              aria-describedby={control['aria-describedby']}
              required
              maxLength={MAX_TITLE}
              autoComplete="off"
              value={title}
              onChange={(event) => {
                setTitle(event.target.value);
              }}
            />
          )}
        </Field>
        <Field label={t('imageEnhancement.tables2d.import.table')} required help={t('imageEnhancement.tables2d.import.tableHelp')} error={problem ?? undefined}>
          {(control) => (
            <input
              key={`table-${String(fileKey)}`}
              id={control.id}
              aria-describedby={control['aria-describedby']}
              aria-invalid={control['aria-invalid']}
              className="input"
              type="file"
              accept=".png,image/png"
              onChange={(event) => {
                choose(event.target.files?.[0] ?? null, setTableFile);
              }}
            />
          )}
        </Field>
        <Field label={t('imageEnhancement.tables2d.import.curve')} help={t('imageEnhancement.tables2d.import.curveHelp')}>
          {(control) => (
            <input
              key={`curve-${String(fileKey)}`}
              id={control.id}
              aria-describedby={control['aria-describedby']}
              className="input"
              type="file"
              accept=".png,image/png"
              onChange={(event) => {
                choose(event.target.files?.[0] ?? null, setCurveFile);
              }}
            />
          )}
        </Field>
        <label className="enhance-note">
          <input
            type="checkbox"
            checked={replace}
            onChange={(event) => {
              setReplace(event.target.checked);
            }}
          />{' '}
          {t('imageEnhancement.tables2d.import.replace')}
        </label>
      </div>
      <div className="enhance-save">
        <Button type="submit" variant="primary" disabled={reason !== null || sending} aria-describedby={reason === null ? undefined : reasonId}>
          <Icon icon={Upload} />
          {t(sending ? 'imageEnhancement.tables2d.import.sending' : 'imageEnhancement.tables2d.import.submit')}
        </Button>
        {reason !== null && (
          <p id={reasonId} className="enhance-note">
            {reason}
          </p>
        )}
      </div>
      {outcome.status === 'error' && (
        <Alert tone="error" title={t('imageEnhancement.tables2d.import.failed')}>
          <p>{presentApiError(outcome.error, i18n).message}</p>
          {detail !== null && <p>{t('imageEnhancement.tables2d.import.detail', { detail })}</p>}
        </Alert>
      )}
      {outcome.status === 'done' && <Alert tone="success">{t('imageEnhancement.tables2d.import.done', { name: outcome.title })}</Alert>}
    </form>
  );
}

/**
 * The two-dimensional false colour tables (task 253): the built-in ones with their credit, the imported ones with
 * their removal, and the form that imports a table (and the curve of its rows) as PNG. Loaded when it is shown.
 */
export function Tables2dSection({ services }: { readonly services: Table2dServices }) {
  const i18n = useI18n();
  const { t } = i18n;
  const load = useCallback((signal: AbortSignal) => services.list({ signal }), [services]);
  const request = useRequest(load);
  const [removing, setRemoving] = useState<ImportedTable2d | null>(null);
  const [failure, setFailure] = useState<unknown>(null);
  const { data } = request;

  const remove = () => {
    const table = removing;
    if (table === null) return;
    setRemoving(null);
    setFailure(null);
    services.deleteTable(table.id).then(
      () => {
        request.reload();
      },
      (error: unknown) => {
        setFailure(error);
        if (isApiClientError(error) && error.code === 'image.table_not_found') request.reload();
      },
    );
  };

  return (
    <section aria-label={t('imageEnhancement.tables2d.title')} className="enhance-tables-2d">
      <h3 className="enhance-tables-subtitle">{t('imageEnhancement.tables2d.title')}</h3>
      <p className="enhance-note">{t('imageEnhancement.tables2d.intro')}</p>
      {data === null && request.status === 'loading' && <LoadingIndicator />}
      {data === null && request.status === 'error' && <ErrorBlock error={request.error} onRetry={request.reload} />}
      {data !== null && (
        <>
          {request.status === 'error' && <ErrorBlock error={request.error} onRetry={request.reload} />}
          {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
          <h4 className="enhance-tables-subtitle">{t('imageEnhancement.tables2d.builtin')}</h4>
          <ul className="enhance-versions">
            {data.builtin.map((table) => (
              <li key={table.id} className="enhance-version">
                <strong className="enhance-version-name">{table.title}</strong>
                <p className="enhance-note">
                  {table.curve === ''
                    ? t('imageEnhancement.tables2d.noCurve')
                    : t('imageEnhancement.tables2d.withCurve', { curve: table.curve })}
                </p>
                {table.columnCurve !== '' && (
                  <p className="enhance-note">{t('imageEnhancement.tables2d.withColumnCurve', { curve: table.columnCurve })}</p>
                )}
                <p className="enhance-note">
                  {t('imageEnhancement.tables2d.credit', {
                    author: table.credit.author,
                    source: table.credit.source,
                    license: table.credit.license,
                  })}
                </p>
                {table.credit.note !== '' && <p className="enhance-note">{table.credit.note}</p>}
                {isWebAddress(table.credit.url) && (
                  <p className="enhance-note">
                    <a href={table.credit.url} target="_blank" rel="noopener noreferrer">
                      {t('imageEnhancement.tables.creditLink')}
                    </a>
                  </p>
                )}
              </li>
            ))}
          </ul>
          <h4 className="enhance-tables-subtitle">{t('imageEnhancement.tables2d.imported')}</h4>
          {data.imported.length === 0 ? (
            <p className="enhance-note">{t('imageEnhancement.tables2d.empty')}</p>
          ) : (
            <ul className="enhance-versions">
              {data.imported.map((table) => (
                <li key={table.id} className="enhance-version">
                  <div className="enhance-version-head">
                    <strong className="enhance-version-name">{table.title}</strong>
                    <Button
                      size="small"
                      variant="danger"
                      aria-label={t('imageEnhancement.tables2d.deleteNamed', { name: table.title })}
                      onClick={() => {
                        setRemoving(table);
                      }}
                    >
                      <Icon icon={Trash2} />
                      {t('imageEnhancement.tables.list.delete')}
                    </Button>
                  </div>
                  <p className="enhance-note">
                    <code>{table.id}</code> ·{' '}
                    {table.hasCurve ? t('imageEnhancement.tables2d.hasCurve') : t('imageEnhancement.tables2d.noCurve')}
                  </p>
                </li>
              ))}
            </ul>
          )}
          <ImportForm tables={data} services={services} onImported={request.reload} />
          <ConfirmDialog
            open={removing !== null}
            title={t('imageEnhancement.tables2d.confirmTitle')}
            message={t('imageEnhancement.tables2d.confirmText', { name: removing?.title ?? '' })}
            confirmLabel={t('common.delete')}
            cancelLabel={t('common.cancel')}
            closeLabel={t('common.close')}
            onCancel={() => {
              setRemoving(null);
            }}
            onConfirm={remove}
          />
        </>
      )}
    </section>
  );
}
