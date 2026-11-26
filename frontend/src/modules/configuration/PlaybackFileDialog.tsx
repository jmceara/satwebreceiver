// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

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
export function PlaybackDialog({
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
