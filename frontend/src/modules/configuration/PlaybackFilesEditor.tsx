// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { FrequencyInput } from '../../components/FrequencyInput';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { ItemDialog } from './ItemDialog';
import type { SaveItem } from './itemSave';
import {
  emptyRow,
  rowProblem,
  rowsToJson,
  type PlaybackMetadata,
  type PlaybackOption,
  type PlaybackRow,
  type RowReason,
} from './playbackFiles';

interface PlaybackFilesEditorProps {
  readonly rows: readonly PlaybackRow[];
  /** The formats and limits the server describes for the entries. */
  readonly metadata: PlaybackMetadata;
  /** Why a row was refused when saving was attempted, by row. */
  readonly rowErrors: Readonly<Record<number, string>>;
  /** The problems the server reported, by their path inside the field (`<name>.sampleRate`). */
  readonly problems: Readonly<Record<string, string>>;
  /** The option name of the field in its section (`playbackFiles`). */
  readonly option: string;
  /** Saves the section with the files replaced (ADR-035: each file is saved from its dialog). */
  readonly saveItem: SaveItem;
}

/** A whole number typed as text; `null` while the text is not one inside the accepted range. */
function parseInteger(text: string, minimum: number | null, maximum: number | null): number | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  if (!Number.isSafeInteger(value)) return null;
  if (minimum !== null && value < minimum) return null;
  if (maximum !== null && value > maximum) return null;
  return value;
}

interface IntegerBoxProps {
  readonly id: string;
  readonly describedBy: string | undefined;
  readonly invalid: boolean;
  readonly value: number | null;
  readonly minimum: number | null;
  readonly maximum: number | null;
  readonly onChange: (value: number | null) => void;
}

/** The text of a whole number, kept while it is typed; a value the range refuses is `null`. */
function IntegerBox({ id, describedBy, invalid, value, minimum, maximum, onChange }: IntegerBoxProps) {
  const [text, setText] = useState(value === null ? '' : String(value));
  const [shown, setShown] = useState(value);
  if (value !== shown) {
    setShown(value);
    if (value !== parseInteger(text, minimum, maximum)) setText(value === null ? '' : String(value));
  }
  return (
    <Input
      id={id}
      type="text"
      inputMode="numeric"
      aria-describedby={describedBy}
      aria-invalid={invalid ? true : undefined}
      value={text}
      onChange={(event) => {
        setText(event.target.value);
        onChange(parseInteger(event.target.value, minimum, maximum));
      }}
    />
  );
}

const REASON_KEYS = {
  missingName: 'configuration.parse.missingName',
  duplicateName: 'configuration.parse.duplicateName',
  missingPath: 'configuration.parse.missingPath',
  missingRate: 'configuration.parse.missingRate',
  missingFrequency: 'configuration.parse.missingFrequency',
} as const satisfies Record<RowReason, string>;

/** The fields of one declared file, the body of its dialog. */
function PlaybackForm({
  index,
  rows,
  metadata,
  problems,
  checked,
  onChange,
}: {
  readonly index: number;
  readonly rows: readonly PlaybackRow[];
  readonly metadata: PlaybackMetadata;
  readonly problems: Readonly<Record<string, string>>;
  /** Whether the missing values are shown (after a first Save). */
  readonly checked: boolean;
  readonly onChange: (row: PlaybackRow) => void;
}) {
  const { t, formatNumber, language } = useI18n();
  const row = rows[index] as PlaybackRow;
  const reason = rowProblem(row, rows, index);
  const server = (option: PlaybackOption | '') => {
    const key = option === '' ? row.name.trim() : `${row.name.trim()}.${option}`;
    return problems[key];
  };
  const set = (change: Partial<PlaybackRow>) => {
    onChange({ ...row, ...change });
  };
  const rate = metadata.sampleRate;
  const frequency = metadata.frequencyHz;
  const rateRange = t('configuration.playback.range', {
    minimum: formatNumber(rate.minimum ?? 0),
    maximum: formatNumber(rate.maximum ?? 0),
  });
  const formats = metadata.format.values ?? [];
  // A name that is empty or used twice is shown at once; the other gaps wait for the save.
  const nameError =
    server('') ??
    (reason === 'duplicateName' || (checked && reason === 'missingName') ? t(REASON_KEYS[reason]) : undefined);
  const gap = (which: RowReason) => (checked && reason === which ? t(REASON_KEYS[which]) : undefined);

  return (
    <>
      <FormGrid>
        <Field
          label={t('configuration.playback.name')}
          help={t('configuration.playback.nameHelp', { maximum: formatNumber(metadata.nameMaxLength ?? 0) })}
          error={nameError}
          required
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              value={row.name}
              onChange={(event) => {
                set({ name: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.playback.path')}
          help={t('configuration.playback.pathHelp')}
          error={server('path') ?? gap('missingPath')}
          required
          wide
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              value={row.path}
              onChange={(event) => {
                set({ path: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('configuration.playback.format')} help={t('configuration.playback.formatHelp')} error={server('format')}>
          {(control) => (
            <Select
              {...control}
              value={row.format}
              onChange={(event) => {
                set({ format: event.target.value });
              }}
            >
              {!formats.includes(row.format) && (
                <option value={row.format}>{row.format === '' ? '—' : row.format}</option>
              )}
              {formats.map((format) => (
                <option key={format} value={format}>
                  {format}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field
          label={t('configuration.playback.sampleRate')}
          help={`${t('configuration.playback.sampleRateHelp')} ${rateRange}`}
          error={server('sampleRate') ?? gap('missingRate')}
          required
        >
          {(control) => (
            <IntegerBox
              id={control.id}
              describedBy={control['aria-describedby']}
              invalid={control['aria-invalid'] === true}
              value={row.sampleRate}
              minimum={rate.minimum}
              maximum={rate.maximum}
              onChange={(value) => {
                set({ sampleRate: value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.playback.frequency')}
          help={t('configuration.playback.frequencyHelp')}
          error={server('frequencyHz') ?? gap('missingFrequency')}
          required
        >
          {(control) => (
            <FrequencyInput
              id={control.id}
              aria-describedby={control['aria-describedby']}
              aria-invalid={control['aria-invalid']}
              value={row.frequencyHz}
              onChange={(hertz) => {
                set({ frequencyHz: hertz !== null && frequency.maximum !== null && hertz > frequency.maximum ? null : hertz });
              }}
              decimalSeparator={language === 'pt-BR' ? ',' : '.'}
              unitLabel={t('configuration.playback.frequencyUnit')}
            />
          )}
        </Field>
      </FormGrid>
    </>
  );
}

/** The dialog of one file (ADR-035): a copy of the rows, saved with this file changed or added. */
function PlaybackDialog({
  index,
  rows: savedRows,
  metadata,
  option,
  saveItem,
  onClose,
}: {
  /** The file being edited, or `null` for a new one. */
  readonly index: number | null;
  readonly rows: readonly PlaybackRow[];
  readonly metadata: PlaybackMetadata;
  readonly option: string;
  readonly saveItem: SaveItem;
  readonly onClose: () => void;
}) {
  const { t } = useI18n();
  const at = index ?? savedRows.length;
  const [rows, setRows] = useState<readonly PlaybackRow[]>(() => (index === null ? [...savedRows, emptyRow(metadata)] : savedRows));
  const [checked, setChecked] = useState(false);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Readonly<Record<string, string>>>({});
  const row = rows[at] as PlaybackRow;

  const save = async () => {
    setChecked(true);
    setError(null);
    if (rowProblem(row, rows, at) !== null) return;
    setSaving(true);
    const result = await saveItem({ [option]: rowsToJson(rows) });
    setSaving(false);
    if (result.ok) {
      onClose();
      return;
    }
    if (result.cancelled) return;
    const found = Object.values(result.details)[0] ?? {};
    setProblems(found);
    setError(result.message ?? (Object.keys(found).length > 0 ? null : t('configuration.saveFailed')));
  };

  return (
    <ItemDialog
      open
      title={index === null ? t('configuration.playback.newTitle') : t('configuration.playback.formTitle', { name: savedRows[index]?.name ?? '' })}
      onCancel={onClose}
      onSave={() => void save()}
      saving={saving}
      error={error}
    >
      <PlaybackForm
        index={at}
        rows={rows}
        metadata={metadata}
        problems={problems}
        checked={checked}
        onChange={(next) => {
          setRows(rows.map((current, position) => (position === at ? next : current)));
        }}
      />
    </ItemDialog>
  );
}

/**
 * The editor of `sdr.playbackFiles` (ADR-018): a table of the declared raw IQ files with add, edit and
 * remove (confirmed), and a form for the one being edited. The formats and the limits come from the
 * metadata of the field; the rules are the server's, which answers with the problems by control.
 */
export function PlaybackFilesEditor({ rows, metadata, rowErrors, problems, option, saveItem }: PlaybackFilesEditorProps) {
  const { t, formatNumber } = useI18n();
  // The file of the open dialog: an index, `'new'`, or none.
  const [editing, setEditing] = useState<number | 'new' | null>(null);
  const [removing, setRemoving] = useState<number | null>(null);
  const [removeError, setRemoveError] = useState<string | null>(null);
  const full = metadata.maxItems !== null && rows.length >= metadata.maxItems;

  const cell = (value: number | null) => (value === null ? '—' : formatNumber(value));
  const hasProblem = (row: PlaybackRow) =>
    Object.keys(problems).some((key) => key === row.name.trim() || key.startsWith(`${row.name.trim()}.`));

  return (
    <div className="playback-files">
      {rows.length === 0 ? (
        <p className="sdr-unavailable">{t('configuration.playback.empty')}</p>
      ) : (
        <div className="playback-scroll">
          <table className="playback-table">
            <caption className="visually-hidden">{t('configuration.playback.caption')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('configuration.playback.name')}</th>
                <th scope="col">{t('configuration.playback.path')}</th>
                <th scope="col">{t('configuration.playback.format')}</th>
                <th scope="col">{t('configuration.playback.sampleRate')}</th>
                <th scope="col">{t('configuration.playback.frequencyHz')}</th>
                <th scope="col">{t('configuration.playback.actions')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, index) => {
                const error = rowErrors[index] ?? (hasProblem(row) ? t('configuration.parse.rowProblems') : undefined);
                return (
                  <tr key={index} className={error === undefined ? undefined : 'has-error'}>
                    <th scope="row">
                      {row.name === '' ? '—' : row.name}
                      {error !== undefined && <span className="field-error">{error}</span>}
                    </th>
                    <td className="playback-path">{row.path === '' ? '—' : row.path}</td>
                    <td>{row.format === '' ? '—' : row.format}</td>
                    <td>{cell(row.sampleRate)}</td>
                    <td>{cell(row.frequencyHz)}</td>
                    <td>
                      <div className="sdr-card-actions">
                        <Button
                          aria-label={t('configuration.playback.editFile', { name: row.name })}
                          onClick={() => {
                            setEditing(index);
                          }}
                        >
                          {t('sdr.card.edit')}
                        </Button>
                        <Button
                          variant="danger"
                          aria-label={t('configuration.playback.removeFile', { name: row.name })}
                          onClick={() => {
                            setRemoving(index);
                          }}
                        >
                          {t('sdr.configured.remove')}
                        </Button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <div className="structured-actions">
        <Button
          disabled={full}
          onClick={() => {
            setEditing('new');
          }}
        >
          {t('configuration.playback.add')}
        </Button>
        {full && <span className="field-help">{t('configuration.playback.full', { maximum: formatNumber(metadata.maxItems) })}</span>}
      </div>

      {removeError !== null && (
        <Alert tone="error" title={t('configuration.notSaved')}>
          {removeError}
        </Alert>
      )}

      {editing !== null && (editing === 'new' || editing < rows.length) && (
        <PlaybackDialog
          key={editing}
          index={editing === 'new' ? null : editing}
          rows={rows}
          metadata={metadata}
          option={option}
          saveItem={saveItem}
          onClose={() => {
            setEditing(null);
          }}
        />
      )}

      <ConfirmDialog
        open={removing !== null}
        title={t('configuration.playback.removeTitle')}
        message={t('configuration.playback.removeText', { name: removing === null ? '' : (rows[removing]?.name ?? '') })}
        confirmLabel={t('sdr.configured.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => {
          const index = removing;
          setRemoving(null);
          if (index === null) return;
          setRemoveError(null);
          void saveItem({ [option]: rowsToJson(rows.filter((_, at) => at !== index)) }).then((result) => {
            if (!result.ok && !result.cancelled) setRemoveError(result.message ?? t('configuration.saveFailed'));
          });
        }}
      />
    </div>
  );
}
