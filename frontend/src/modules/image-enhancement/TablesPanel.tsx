// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronDown, ChevronUp, Trash2, Upload } from 'lucide-react';
import { useId, useState, type SubmitEvent } from 'react';

import { presentApiError } from '../../api/present';
import { isApiClientError } from '../../api/errors';
import {
  TABLE_KINDS,
  type ImageTables,
  type ImportedTable,
  type ImportedTables,
  type TableFormat,
  type TableImport,
  type TableKind,
} from '../../api/imageTables';
import type { RequestResult } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { formatBytes } from '../../components/bytes';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { readAsBase64, readAsText } from './readFile';
import { Tables2dSection, type Table2dServices } from './Tables2dSection';
import { useRangeText } from './TablePicker';

export interface TableServices {
  readonly importTable: (table: TableImport) => Promise<ImportedTables>;
  readonly deleteTable: (id: string) => Promise<null>;
}

interface TablesPanelProps {
  readonly request: RequestResult<ImageTables>;
  readonly services: TableServices;
  /** The two-dimensional tables (task 253); without it the section is not shown. */
  readonly tables2d?: Table2dServices | undefined;
}

const FORMAT_KEYS: Readonly<Record<TableFormat, TranslationKey>> = {
  text: 'imageEnhancement.tables.format.text',
  goestools: 'imageEnhancement.tables.format.goestools',
  'png-strip': 'imageEnhancement.tables.format.pngStrip',
};

/** The formats a kind of table can be imported in: a Goestools file only holds gradients. */
export function formatsOf(kind: TableKind): readonly TableFormat[] {
  return kind === 'gradient' ? ['text', 'goestools', 'png-strip'] : ['text', 'png-strip'];
}

const ACCEPT: Readonly<Record<TableFormat, string>> = {
  text: '.txt,.conf,.toml,text/plain',
  goestools: '.conf,.toml,.txt,text/plain',
  'png-strip': '.png,image/png',
};

/** The number a text stands for (a decimal comma is accepted), or `null`. */
function parseNumber(text: string): number | null {
  const cleaned = text.trim().replace(',', '.');
  if (cleaned === '') return null;
  const value = Number(cleaned);
  return Number.isFinite(value) ? value : null;
}

interface ImportFormProps {
  readonly tables: ImageTables;
  readonly services: TableServices;
  readonly onImported: () => void;
}

type Outcome =
  | { readonly status: 'idle' }
  | { readonly status: 'sending' }
  | { readonly status: 'done'; readonly items: readonly ImportedTable[] }
  | { readonly status: 'error'; readonly error: unknown };

function ImportForm({ tables, services, onImported }: ImportFormProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const { limits } = tables;
  const [kind, setKind] = useState<TableKind>('gradient');
  const [format, setFormat] = useState<TableFormat>('text');
  const [name, setName] = useState('');
  const [file, setFile] = useState<File | null>(null);
  const [fileProblem, setFileProblem] = useState<string | null>(null);
  const [unit, setUnit] = useState('');
  const [min, setMin] = useState('');
  const [max, setMax] = useState('');
  const [outcome, setOutcome] = useState<Outcome>({ status: 'idle' });
  const [fileKey, setFileKey] = useState(0);
  const helpId = useId();
  const reasonId = useId();

  const stripValues = kind === 'gradient' && format === 'png-strip';
  const minValue = parseNumber(min);
  const maxValue = parseNumber(max);
  let reason: string | null = null;
  if (name.trim() === '') reason = t('imageEnhancement.tables.import.reasonName');
  else if (file === null) reason = fileProblem ?? t('imageEnhancement.tables.import.reasonFile');
  else if (stripValues && (minValue === null || maxValue === null || minValue === maxValue)) {
    reason = t('imageEnhancement.tables.import.reasonMinMax');
  }
  const sending = outcome.status === 'sending';

  const chooseKind = (next: TableKind) => {
    setKind(next);
    if (!formatsOf(next).includes(format)) setFormat('text');
  };
  const chooseFile = (chosen: File | null) => {
    setOutcome({ status: 'idle' });
    if (chosen !== null && chosen.size > limits.maxBytes) {
      setFile(null);
      setFileKey((value) => value + 1);
      setFileProblem(
        t('imageEnhancement.tables.import.fileTooBig', {
          size: formatBytes(chosen.size, formatNumber),
          max: formatBytes(limits.maxBytes, formatNumber),
        }),
      );
      return;
    }
    setFileProblem(null);
    setFile(chosen);
  };

  const submit = (event: SubmitEvent) => {
    event.preventDefault();
    if (reason !== null || file === null || sending) return;
    setOutcome({ status: 'sending' });
    const send = async () => {
      let content: Pick<TableImport, 'data' | 'dataBase64'>;
      try {
        content = format === 'png-strip' ? { dataBase64: await readAsBase64(file) } : { data: await readAsText(file) };
      } catch {
        setOutcome({ status: 'idle' });
        setFileProblem(t('imageEnhancement.tables.import.readFailed'));
        return;
      }
      const body: TableImport = {
        kind,
        name: name.trim(),
        format,
        ...content,
        ...(kind === 'gradient' && unit.trim() !== '' ? { unit: unit.trim() } : {}),
        ...(stripValues && minValue !== null && maxValue !== null ? { min: minValue, max: maxValue } : {}),
      };
      try {
        const result = await services.importTable(body);
        setOutcome({ status: 'done', items: result.items });
        setName('');
        setFile(null);
        setFileKey((value) => value + 1);
        onImported();
      } catch (error: unknown) {
        setOutcome({ status: 'error', error });
      }
    };
    void send();
  };

  let failure: string | null = null;
  let detail: string | null = null;
  if (outcome.status === 'error') {
    failure = presentApiError(outcome.error, i18n).message;
    if (isApiClientError(outcome.error) && outcome.error.code === 'image.invalid_table') {
      detail = outcome.error.fields[0]?.message ?? null;
    }
  }

  return (
    <form className="enhance-tables-form" onSubmit={submit} aria-labelledby={`${helpId}-title`} noValidate>
      <h3 id={`${helpId}-title`} className="enhance-tables-subtitle">
        {t('imageEnhancement.tables.import.title')}
      </h3>
      <p className="enhance-note">
        {t('imageEnhancement.tables.import.limits', {
          size: formatBytes(limits.maxBytes, formatNumber),
          strip: formatNumber(limits.maxStrip),
          count: formatNumber(limits.maxImported),
          name: formatNumber(limits.maxName),
        })}
      </p>
      <div className="enhance-tables-fields">
        <Field label={t('imageEnhancement.tables.import.kind')}>
          {(control) => (
            <Select
              id={control.id}
              aria-describedby={control['aria-describedby']}
              value={kind}
              onChange={(event) => {
                chooseKind(event.target.value as TableKind);
              }}
            >
              {TABLE_KINDS.map((option) => (
                <option key={option} value={option}>
                  {t(`imageEnhancement.tables.kind.${option}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t('imageEnhancement.tables.import.name')} required>
          {(control) => (
            <Input
              id={control.id}
              aria-describedby={control['aria-describedby']}
              required
              maxLength={limits.maxName}
              autoComplete="off"
              value={name}
              onChange={(event) => {
                setName(event.target.value);
              }}
            />
          )}
        </Field>
        <Field label={t('imageEnhancement.tables.import.format')}>
          {(control) => (
            <Select
              id={control.id}
              aria-describedby={control['aria-describedby']}
              value={format}
              onChange={(event) => {
                setFormat(event.target.value as TableFormat);
                setFile(null);
                setFileKey((value) => value + 1);
                setFileProblem(null);
              }}
            >
              {formatsOf(kind).map((option) => (
                <option key={option} value={option}>
                  {t(FORMAT_KEYS[option])}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field
          label={t('imageEnhancement.tables.import.file')}
          required
          error={fileProblem ?? undefined}
          help={format === 'goestools' ? t('imageEnhancement.tables.import.goestoolsHelp') : undefined}
        >
          {(control) => (
            <input
              key={fileKey}
              id={control.id}
              aria-describedby={control['aria-describedby']}
              aria-invalid={control['aria-invalid']}
              className="input"
              type="file"
              accept={ACCEPT[format]}
              onChange={(event) => {
                chooseFile(event.target.files?.[0] ?? null);
              }}
            />
          )}
        </Field>
        {kind === 'gradient' && (
          <Field label={t('imageEnhancement.tables.import.unit')} help={t('imageEnhancement.tables.import.unitHelp')}>
            {(control) => (
              <Input
                id={control.id}
                aria-describedby={control['aria-describedby']}
                autoComplete="off"
                value={unit}
                onChange={(event) => {
                  setUnit(event.target.value);
                }}
              />
            )}
          </Field>
        )}
        {stripValues && (
          <>
            <Field label={t('imageEnhancement.tables.import.min')} required help={t('imageEnhancement.tables.import.minMaxHelp')}>
              {(control) => (
                <Input
                  id={control.id}
                  aria-describedby={control['aria-describedby']}
                  required
                  inputMode="decimal"
                  autoComplete="off"
                  value={min}
                  onChange={(event) => {
                    setMin(event.target.value);
                  }}
                />
              )}
            </Field>
            <Field label={t('imageEnhancement.tables.import.max')} required>
              {(control) => (
                <Input
                  id={control.id}
                  aria-describedby={control['aria-describedby']}
                  required
                  inputMode="decimal"
                  autoComplete="off"
                  value={max}
                  onChange={(event) => {
                    setMax(event.target.value);
                  }}
                />
              )}
            </Field>
          </>
        )}
      </div>
      <div className="enhance-save">
        <Button type="submit" variant="primary" disabled={reason !== null || sending} aria-describedby={reason === null ? undefined : reasonId}>
          <Icon icon={Upload} />
          {t(sending ? 'imageEnhancement.tables.import.sending' : 'imageEnhancement.tables.import.submit')}
        </Button>
        {reason !== null && (
          <p id={reasonId} className="enhance-note">
            {reason}
          </p>
        )}
      </div>
      {failure !== null && outcome.status === 'error' && (
        <Alert tone="error" title={t('imageEnhancement.tables.import.failed')}>
          <p>{failure}</p>
          {detail !== null && <p>{t('imageEnhancement.tables.import.detail', { detail })}</p>}
        </Alert>
      )}
      {outcome.status === 'done' && (
        <Alert tone="success">
          {t('imageEnhancement.tables.import.done', {
            count: outcome.items.length,
            names: outcome.items.map((item) => item.name).join(', '),
          })}
        </Alert>
      )}
    </form>
  );
}

function ImportedList({ tables, services, onChanged }: { readonly tables: ImageTables; readonly services: TableServices; readonly onChanged: () => void }) {
  const i18n = useI18n();
  const { t, formatNumber, formatDateTime } = i18n;
  const rangeText = useRangeText();
  const [removing, setRemoving] = useState<ImportedTable | null>(null);
  const [failure, setFailure] = useState<unknown>(null);

  const remove = () => {
    const table = removing;
    if (table === null) return;
    setRemoving(null);
    setFailure(null);
    services.deleteTable(table.id).then(
      () => {
        onChanged();
      },
      (error: unknown) => {
        setFailure(error);
        // A table that is already gone changes the list too.
        if (isApiClientError(error) && error.code === 'image.table_not_found') onChanged();
      },
    );
  };

  return (
    <section aria-label={t('imageEnhancement.tables.list.title')}>
      <h3 className="enhance-tables-subtitle">{t('imageEnhancement.tables.list.title')}</h3>
      {failure !== null && (
        <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>
      )}
      {tables.imported.length === 0 ? (
        <p className="enhance-note">{t('imageEnhancement.tables.list.empty')}</p>
      ) : (
        <ul className="enhance-versions">
          {tables.imported.map((table) => (
            <li key={table.id} className="enhance-version">
              <div className="enhance-version-head">
                <strong className="enhance-version-name">{table.name}</strong>
                <Button
                  size="small"
                  variant="danger"
                  aria-label={t('imageEnhancement.tables.list.deleteNamed', { name: table.name })}
                  onClick={() => {
                    setRemoving(table);
                  }}
                >
                  <Icon icon={Trash2} />
                  {t('imageEnhancement.tables.list.delete')}
                </Button>
              </div>
              <dl className="enhance-saved-facts">
                <dt>{t('imageEnhancement.tables.list.kind')}</dt>
                <dd>{t(`imageEnhancement.tables.kind.${table.kind}`)}</dd>
                <dt>{t('imageEnhancement.tables.list.entries')}</dt>
                <dd>{formatNumber(table.entries)}</dd>
                <dt>{t('imageEnhancement.tables.list.range')}</dt>
                <dd>{rangeText(table.range, '') ?? t('imageEnhancement.tables.list.none')}</dd>
                <dt>{t('imageEnhancement.tables.list.unit')}</dt>
                <dd>{table.unit === '' ? t('imageEnhancement.tables.list.none') : table.unit}</dd>
                <dt>{t('imageEnhancement.tables.list.format')}</dt>
                <dd>{t(FORMAT_KEYS[table.format])}</dd>
                <dt>{t('imageEnhancement.tables.list.created')}</dt>
                <dd>
                  <time dateTime={table.createdAt}>{formatDateTime(new Date(table.createdAt), 'utc')}</time>
                </dd>
              </dl>
            </li>
          ))}
        </ul>
      )}
      <ConfirmDialog
        open={removing !== null}
        title={t('imageEnhancement.tables.list.confirmTitle')}
        message={t('imageEnhancement.tables.list.confirmText', { name: removing?.name ?? '' })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={remove}
      />
    </section>
  );
}

/**
 * The tables the operator imported, with the form that imports one (task 103). The panel starts closed: the screen
 * is long and most chains use a built-in table. Files are read in the browser and sent as JSON; one larger than
 * the server accepts is refused here, before anything is sent.
 */
export function TablesPanel({ request, services, tables2d }: TablesPanelProps) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const bodyId = useId();
  const { data } = request;
  return (
    <Card>
      <CardHeader
        title={t('imageEnhancement.tables.title')}
        subtitle={t('imageEnhancement.tables.subtitle')}
        actions={
          <Button
            size="small"
            aria-expanded={open}
            aria-controls={bodyId}
            onClick={() => {
              setOpen(!open);
            }}
          >
            <Icon icon={open ? ChevronUp : ChevronDown} />
            {t(open ? 'imageEnhancement.tables.hide' : 'imageEnhancement.tables.show')}
          </Button>
        }
      />
      <CardBody>
        <div id={bodyId} hidden={!open} className="enhance-tables">
          {open && data === null && request.status === 'error' && <ErrorBlock error={request.error} onRetry={request.reload} />}
          {open && data === null && request.status === 'loading' && <LoadingIndicator />}
          {open && data !== null && (
            <>
              {request.status === 'error' && <ErrorBlock error={request.error} onRetry={request.reload} />}
              <ImportedList tables={data} services={services} onChanged={request.reload} />
              <ImportForm tables={data} services={services} onImported={request.reload} />
              {tables2d !== undefined && <Tables2dSection services={tables2d} />}
            </>
          )}
        </div>
      </CardBody>
    </Card>
  );
}
