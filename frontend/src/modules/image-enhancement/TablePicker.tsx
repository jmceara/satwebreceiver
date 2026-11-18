// SPDX-License-Identifier: GPL-3.0-or-later

import { useState, type ReactNode } from 'react';

import type { OperationInfo, ParameterDescriptor, ParameterValue } from '../../api/enhancement';
import { TABLE_KINDS, type BuiltinTable, type ImageTables, type ImportedTable, type TableKind, type TableRange } from '../../api/imageTables';
import { Alert } from '../../components/Alert';
import { Field } from '../../components/Field';
import { Select } from '../../components/Select';
import { Textarea } from '../../components/Textarea';
import { useI18n } from '../../i18n/useI18n';
import type { Names } from './useNames';

/** The catalog of tables as the screen holds it: what the server sent, or why it did not. */
export interface TableCatalog {
  readonly status: 'loading' | 'success' | 'error';
  readonly data: ImageTables | null;
}

/** The name of the parameter that picks a table and of the one that holds a table written as text. */
export const PRESET = 'preset';
export const CUSTOM = 'custom';

/**
 * The kind of table a step of `operation` takes, or `null` when it takes none: an operation with a choice `preset` that
 * offers `custom` and a text `custom` (the kind is the identifier of the operation: a lookup table, a colour map or a
 * gradient).
 */
export function pickerKind(operation: OperationInfo): TableKind | null {
  const kind = TABLE_KINDS.find((candidate) => candidate === operation.id);
  if (kind === undefined) return null;
  const preset = operation.parameters.find((parameter) => parameter.name === PRESET);
  const custom = operation.parameters.find((parameter) => parameter.name === CUSTOM);
  return preset?.type === 'choice' && preset.options.includes(CUSTOM) && custom?.type === 'text' ? kind : null;
}

/** A link is shown only when it is a web address. */
export function isWebAddress(url: string): boolean {
  return /^https?:\/\/\S+$/i.test(url);
}

interface TablePickerProps {
  readonly operation: OperationInfo;
  readonly kind: TableKind;
  readonly values: Readonly<Record<string, ParameterValue>>;
  readonly onChange: (changes: Readonly<Record<string, ParameterValue>>) => void;
  readonly catalog: TableCatalog;
  readonly names: Names;
  /** What the server said is wrong with the table. */
  readonly serverProblem: string | undefined;
  /** The text of the table is longer than the descriptor allows. */
  readonly tooLong: boolean;
  /** Renders a parameter the plain way (when the catalog is not there). */
  readonly field: (descriptor: ParameterDescriptor) => ReactNode;
}

function CreditLine({ table }: { readonly table: BuiltinTable }) {
  const { t } = useI18n();
  const { credit } = table;
  return (
    <div className="enhance-credit" data-testid="table-credit">
      <p className="enhance-credit-heading">{t('imageEnhancement.tables.creditHeading')}</p>
      <ul>
        {credit.source !== '' && <li>{t('imageEnhancement.tables.creditSource', { source: credit.source })}</li>}
        {credit.author !== '' && <li>{t('imageEnhancement.tables.creditAuthor', { author: credit.author })}</li>}
        {credit.license !== '' && <li>{t('imageEnhancement.tables.creditLicense', { license: credit.license })}</li>}
        {credit.note !== '' && <li>{credit.note}</li>}
      </ul>
      {isWebAddress(credit.url) && (
        <a href={credit.url} target="_blank" rel="noopener noreferrer">
          {t('imageEnhancement.tables.creditLink')}
        </a>
      )}
    </div>
  );
}

/** The range and unit of a table as one phrase, or `null` when it has no range. */
export function useRangeText(): (range: TableRange | null, unit: string) => string | null {
  const { t, formatNumber } = useI18n();
  return (range, unit) => {
    if (range === null) return null;
    const values = { min: formatNumber(range.min), max: formatNumber(range.max) };
    return unit === '' ? t('imageEnhancement.tables.rangeNoUnit', values) : t('imageEnhancement.tables.range', { unit, ...values });
  };
}

/**
 * The table of a lookup-table, colour-map or gradient step: one list with the built-in tables (each with its
 * description, range, origin and license beside it), the tables the operator imported and a text written by hand.
 * It writes the two parameters the operation reads: a built-in table is `preset` = its identifier with an empty
 * `custom`; an imported table or a written text is `preset` = `custom` with the table in `custom`. Without the
 * catalog the plain list of identifiers stays, so the step can still be edited.
 */
export function TablePicker({ operation, kind, values, onChange, catalog, names, serverProblem, tooLong, field }: TablePickerProps) {
  const { t, formatNumber } = useI18n();
  const rangeText = useRangeText();
  const [forcedText, setForcedText] = useState(false);
  const preset = typeof values[PRESET] === 'string' ? values[PRESET] : '';
  const custom = typeof values[CUSTOM] === 'string' ? values[CUSTOM] : '';
  const presetDescriptor = operation.parameters.find((parameter) => parameter.name === PRESET);
  const customDescriptor = operation.parameters.find((parameter) => parameter.name === CUSTOM);
  if (presetDescriptor === undefined || customDescriptor === undefined || customDescriptor.type !== 'text') return null;

  const { data } = catalog;
  if (data === null) {
    return (
      <>
        {catalog.status === 'error' && <Alert tone="attention">{t('imageEnhancement.tables.fallback')}</Alert>}
        {field(presetDescriptor)}
        {preset === CUSTOM && field(customDescriptor)}
      </>
    );
  }

  const builtin = data.builtin.filter((table) => table.kind === kind);
  const imported = data.imported.filter((table) => table.kind === kind);
  const matched: ImportedTable | undefined = !forcedText && preset === CUSTOM && custom !== '' ? imported.find((table) => table.definition === custom) : undefined;
  const chosenBuiltin = preset === CUSTOM ? undefined : builtin.find((table) => table.id === preset);
  let current: string;
  if (preset !== CUSTOM) current = `b:${preset}`;
  else if (matched !== undefined) current = `i:${matched.id}`;
  else current = CUSTOM;

  const choose = (value: string) => {
    if (value === CUSTOM) {
      setForcedText(true);
      onChange({ [PRESET]: CUSTOM });
      return;
    }
    setForcedText(false);
    if (value.startsWith('b:')) {
      onChange({ [PRESET]: value.slice(2), [CUSTOM]: '' });
      return;
    }
    const table = imported.find((candidate) => `i:${candidate.id}` === value);
    if (table !== undefined) onChange({ [PRESET]: CUSTOM, [CUSTOM]: table.definition });
  };

  const label = names.parameter(operation.id, PRESET);
  const hasCurrent = current === CUSTOM || current.startsWith('i:') || builtin.some((table) => `b:${table.id}` === current);
  const facts: string[] = [];
  if (chosenBuiltin !== undefined) {
    const range = rangeText(chosenBuiltin.range, chosenBuiltin.unit);
    if (range !== null) facts.push(range);
    else if (chosenBuiltin.unit !== '') facts.push(chosenBuiltin.unit);
    if (chosenBuiltin.transparent) facts.push(t('imageEnhancement.tables.transparent'));
  }
  if (matched !== undefined) {
    facts.push(t('imageEnhancement.tables.importedFacts', { entries: formatNumber(matched.entries) }));
    const range = rangeText(matched.range, matched.unit);
    if (range !== null) facts.push(range);
    if (matched.transparent) facts.push(t('imageEnhancement.tables.transparent'));
  }

  return (
    <>
      <Field label={label} error={preset === CUSTOM ? undefined : serverProblem}>
        {(control) => (
          <Select
            id={control.id}
            aria-describedby={control['aria-describedby']}
            aria-invalid={control['aria-invalid']}
            value={current}
            onChange={(event) => {
              choose(event.target.value);
            }}
          >
            {!hasCurrent && <option value={current}>{preset}</option>}
            {builtin.length > 0 && (
              <optgroup label={t('imageEnhancement.tables.groupBuiltin')}>
                {builtin.map((table) => (
                  <option key={table.id} value={`b:${table.id}`}>
                    {table.title}
                  </option>
                ))}
              </optgroup>
            )}
            {imported.length > 0 && (
              <optgroup label={t('imageEnhancement.tables.groupImported')}>
                {imported.map((table) => (
                  <option key={table.id} value={`i:${table.id}`}>
                    {table.name}
                  </option>
                ))}
              </optgroup>
            )}
            <optgroup label={t('imageEnhancement.tables.groupCustom')}>
              <option value={CUSTOM}>{t('imageEnhancement.tables.customOption')}</option>
            </optgroup>
          </Select>
        )}
      </Field>
      {chosenBuiltin !== undefined && (
        <div className="enhance-table-info">
          {chosenBuiltin.description !== '' && <p>{chosenBuiltin.description}</p>}
          {facts.length > 0 && <p className="enhance-table-facts">{facts.join(' · ')}</p>}
          <CreditLine table={chosenBuiltin} />
        </div>
      )}
      {matched !== undefined && <p className="enhance-table-facts">{facts.join(' · ')}</p>}
      {preset === CUSTOM && matched === undefined && (
        <Field
          label={names.parameter(operation.id, CUSTOM)}
          error={tooLong ? t('imageEnhancement.problem.tooLong', { max: formatNumber(customDescriptor.maxLength) }) : serverProblem}
          help={`${t(`imageEnhancement.tables.hint.${kind}`)} ${t('imageEnhancement.tables.used', {
            used: formatNumber(custom.length),
            max: formatNumber(customDescriptor.maxLength),
          })}`}
        >
          {(control) => (
            <Textarea
              id={control.id}
              aria-describedby={control['aria-describedby']}
              aria-invalid={control['aria-invalid']}
              className="enhance-textarea"
              rows={6}
              spellCheck={false}
              autoCapitalize="off"
              autoComplete="off"
              value={custom}
              onChange={(event) => {
                // Typing a text that happens to equal an imported table keeps the text box.
                setForcedText(true);
                onChange({ [CUSTOM]: event.target.value });
              }}
            />
          )}
        </Field>
      )}
    </>
  );
}
