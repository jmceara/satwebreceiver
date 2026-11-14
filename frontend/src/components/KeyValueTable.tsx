// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert, Plus, Trash2 } from 'lucide-react';
import { useEffect, useId, useRef, type ReactNode } from 'react';

import { Button } from './Button';
import { cx } from './cx';
import { Icon } from './Icon';
import { IconButton } from './IconButton';
import { Input } from './Input';
import { Select } from './Select';

/** One entry of the table: a key and its typed value. */
export interface KeyValueRow<V> {
  readonly key: string;
  readonly value: V;
}

/** A key that can be chosen. */
export interface KeyChoice {
  readonly value: string;
  /** Text of the option, translated. */
  readonly label: string;
}

/** What a cell control receives so that it is named, marked invalid and linked to its problem. */
export interface CellControlProps {
  readonly id: string;
  readonly 'aria-label': string;
  readonly 'aria-invalid': true | undefined;
  readonly 'aria-describedby': string | undefined;
}

/** How the key of a row is entered. */
export type KeyControl<V> =
  | {
      /** A select of the given choices; a key already used by another row cannot be chosen. */
      readonly kind: 'select';
      readonly choices: readonly KeyChoice[];
      /** Text of the empty option of a new row, translated. */
      readonly placeholder: string;
    }
  | { readonly kind: 'text'; readonly maxLength?: number | null | undefined }
  | {
      /** A control drawn by the caller (for example two dependent selects). */
      readonly kind: 'custom';
      readonly render: (
        row: KeyValueRow<V>,
        index: number,
        control: CellControlProps & { readonly onChange: (key: string) => void; readonly taken: ReadonlySet<string> },
      ) => ReactNode;
      /** Whether every possible key is used, so no row can be added. */
      readonly exhausted?: ((taken: ReadonlySet<string>) => boolean) | undefined;
    };

export interface KeyValueTableProps<V> {
  /** Id of the table, from the `Field` that labels it. */
  readonly id?: string | undefined;
  readonly 'aria-describedby'?: string | undefined;
  readonly rows: readonly KeyValueRow<V>[];
  readonly onChange: (rows: KeyValueRow<V>[]) => void;
  readonly keyControl: KeyControl<V>;
  /** Column titles, translated. */
  readonly keyHeader: string;
  readonly valueHeader: string;
  /** Accessible names of the controls of a row (0-based index), translated. */
  readonly keyLabel: (index: number) => string;
  readonly valueLabel: (index: number, key: string) => string;
  readonly removeLabel: (index: number) => string;
  /** The value control of a row. */
  readonly renderValue: (
    row: KeyValueRow<V>,
    index: number,
    control: CellControlProps & { readonly onChange: (value: V) => void },
  ) => ReactNode;
  /** Value of a new row. */
  readonly newValue: () => V;
  /** Value of a row whose key changed (for example a flag parameter takes a flag). */
  readonly valueForKey?: ((key: string, previous: V) => V) | undefined;
  /** Information below the controls of a row: unit, accepted range, default. */
  readonly detail?: ((row: KeyValueRow<V>, index: number) => ReactNode) | undefined;
  /** Problem of each row, by row index. A repeated key is reported here by the table itself. */
  readonly errors?: Readonly<Record<number, string>> | undefined;
  /** Message of a row whose key is already used by an earlier row, translated. */
  readonly duplicateText: string;
  readonly addLabel: string;
  readonly emptyText: string;
  /** Most rows accepted: the add button is disabled at the limit. */
  readonly maxItems?: number | null | undefined;
}

/** Index of every row whose non-empty key is already used by an earlier row. */
export function duplicateRows(rows: readonly { readonly key: string }[]): Set<number> {
  const seen = new Set<string>();
  const repeated = new Set<number>();
  rows.forEach((row, index) => {
    if (row.key === '') return;
    if (seen.has(row.key)) repeated.add(index);
    seen.add(row.key);
  });
  return repeated;
}

/**
 * A table of keys and typed values: a key control (select, text or one drawn by the caller), a
 * value control drawn by the caller, a remove button per row and an add button. Repeated keys are
 * prevented (choices used by another row are disabled) and reported on the row. Texts come from
 * the caller; the rules of the values stay the server's.
 */
export function KeyValueTable<V>({
  id,
  'aria-describedby': describedBy,
  rows,
  onChange,
  keyControl,
  keyHeader,
  valueHeader,
  keyLabel,
  valueLabel,
  removeLabel,
  renderValue,
  newValue,
  valueForKey,
  detail,
  errors,
  duplicateText,
  addLabel,
  emptyText,
  maxItems,
}: KeyValueTableProps<V>) {
  const base = useId();
  const rowElements = useRef<(HTMLLIElement | null)[]>([]);
  const addButton = useRef<HTMLButtonElement | null>(null);
  const pendingFocus = useRef<number | null>(null);

  useEffect(() => {
    const focus = pendingFocus.current;
    if (focus === null) return;
    pendingFocus.current = null;
    const target =
      focus < rows.length
        ? rowElements.current[focus]?.querySelector<HTMLElement>('input, select, button')
        : addButton.current;
    target?.focus();
  });

  const duplicates = duplicateRows(rows);
  const keys = new Set(rows.map((row) => row.key).filter((key) => key !== ''));
  const exhausted =
    keyControl.kind === 'select'
      ? keyControl.choices.every((choice) => keys.has(choice.value))
      : keyControl.kind === 'custom' && keyControl.exhausted !== undefined
        ? keyControl.exhausted(keys)
        : false;
  const full = (maxItems !== null && maxItems !== undefined && rows.length >= maxItems) || exhausted;

  const replace = (index: number, row: KeyValueRow<V>) => {
    onChange(rows.map((current, at) => (at === index ? row : current)));
  };
  const setKey = (index: number, row: KeyValueRow<V>, key: string) => {
    replace(index, { key, value: valueForKey === undefined ? row.value : valueForKey(key, row.value) });
  };

  return (
    <div className="structured-editor" id={id} aria-describedby={describedBy}>
      {rows.length === 0 ? (
        <p className="structured-empty">{emptyText}</p>
      ) : (
        <>
          <div className="structured-head" aria-hidden="true">
            <span>{keyHeader}</span>
            <span>{valueHeader}</span>
          </div>
          <ul className="structured-rows">
            {rows.map((row, index) => {
              const error = errors?.[index] ?? (duplicates.has(index) ? duplicateText : undefined);
              const errorId = `${base}-${String(index)}-error`;
              const invalid = error !== undefined ? true : undefined;
              const errorRef = error !== undefined ? errorId : undefined;
              const keyProps: CellControlProps = {
                id: `${base}-${String(index)}-key`,
                'aria-label': keyLabel(index),
                'aria-invalid': invalid,
                'aria-describedby': errorRef,
              };
              const valueProps: CellControlProps = {
                id: `${base}-${String(index)}-value`,
                'aria-label': valueLabel(index, row.key),
                'aria-invalid': invalid,
                'aria-describedby': errorRef,
              };
              const taken = new Set([...keys].filter((key) => key !== row.key));
              return (
                <li
                  // Rows have no identity of their own while the key is edited: the index is it.
                  key={index}
                  ref={(element) => {
                    rowElements.current[index] = element;
                  }}
                  className={cx('structured-row', error !== undefined && 'has-error')}
                >
                  <div className="structured-cells structured-pair">
                    <div className="structured-key">
                      {keyControl.kind === 'select' ? (
                        <Select
                          {...keyProps}
                          value={row.key}
                          onChange={(event) => {
                            setKey(index, row, event.target.value);
                          }}
                        >
                          {row.key === '' && <option value="">{keyControl.placeholder}</option>}
                          {keyControl.choices.map((choice) => (
                            <option key={choice.value} value={choice.value} disabled={taken.has(choice.value)}>
                              {choice.label}
                            </option>
                          ))}
                        </Select>
                      ) : keyControl.kind === 'text' ? (
                        <Input
                          {...keyProps}
                          type="text"
                          value={row.key}
                          maxLength={keyControl.maxLength ?? undefined}
                          onChange={(event) => {
                            setKey(index, row, event.target.value);
                          }}
                        />
                      ) : (
                        keyControl.render(row, index, {
                          ...keyProps,
                          taken,
                          onChange: (key) => {
                            setKey(index, row, key);
                          },
                        })
                      )}
                    </div>
                    <div className="structured-value">
                      {renderValue(row, index, {
                        ...valueProps,
                        onChange: (value) => {
                          replace(index, { key: row.key, value });
                        },
                      })}
                    </div>
                    <IconButton
                      label={removeLabel(index)}
                      tone="danger"
                      onClick={() => {
                        onChange(rows.filter((_, at) => at !== index));
                        pendingFocus.current = index < rows.length - 1 ? index : index > 0 ? index - 1 : rows.length;
                      }}
                    >
                      <Icon icon={Trash2} />
                    </IconButton>
                  </div>
                  {detail !== undefined && <div className="structured-detail">{detail(row, index)}</div>}
                  {error !== undefined && (
                    <p className="field-error" id={errorId}>
                      <Icon icon={CircleAlert} />
                      {error}
                    </p>
                  )}
                </li>
              );
            })}
          </ul>
        </>
      )}
      <div className="structured-actions">
        <Button
          ref={addButton}
          variant="secondary"
          size="small"
          disabled={full}
          onClick={() => {
            onChange([...rows, { key: '', value: newValue() }]);
            pendingFocus.current = rows.length;
          }}
        >
          <Icon icon={Plus} />
          {addLabel}
        </Button>
      </div>
    </div>
  );
}
