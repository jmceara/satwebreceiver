// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert, Plus, Trash2 } from 'lucide-react';
import { useEffect, useId, useRef, type HTMLAttributes } from 'react';

import { Button } from './Button';
import { cx } from './cx';
import { Icon } from './Icon';
import { IconButton } from './IconButton';
import { Input } from './Input';

export interface ListEditorProps {
  /** Id of the editor, from the `Field` that labels it. */
  readonly id?: string | undefined;
  readonly 'aria-describedby'?: string | undefined;
  /** The rows, as typed (an empty row is kept until it is removed). */
  readonly items: readonly string[];
  readonly onChange: (items: string[]) => void;
  /** Accessible name of the input of a row (0-based index), translated. */
  readonly itemLabel: (index: number) => string;
  /** Accessible name of the remove button of a row, translated. */
  readonly removeLabel: (index: number) => string;
  readonly addLabel: string;
  /** Shown while the list has no row. */
  readonly emptyText: string;
  /** Message of each row with a problem, by row index. */
  readonly errors?: Readonly<Record<number, string>> | undefined;
  /** Most rows accepted: the add button is disabled at the limit. */
  readonly maxItems?: number | null | undefined;
  /** Longest text of a row, in characters (the server counts bytes and decides). */
  readonly maxLength?: number | null | undefined;
  readonly inputMode?: HTMLAttributes<HTMLInputElement>['inputMode'];
}

/**
 * A list of texts edited row by row: one input per item, a remove button per row and an add
 * button. The new row takes the focus; after a removal the focus moves to the next row, or to the
 * add button when none is left. Each row shows its own problem. Texts come from the caller.
 */
export function ListEditor({
  id,
  'aria-describedby': describedBy,
  items,
  onChange,
  itemLabel,
  removeLabel,
  addLabel,
  emptyText,
  errors,
  maxItems,
  maxLength,
  inputMode,
}: ListEditorProps) {
  const base = useId();
  const inputs = useRef<(HTMLInputElement | null)[]>([]);
  const addButton = useRef<HTMLButtonElement | null>(null);
  /** Row to focus after the next render (an index past the end means the add button). */
  const pendingFocus = useRef<number | null>(null);

  useEffect(() => {
    const focus = pendingFocus.current;
    if (focus === null) return;
    pendingFocus.current = null;
    (focus < items.length ? inputs.current[focus] : addButton.current)?.focus();
  });

  const full = maxItems !== null && maxItems !== undefined && items.length >= maxItems;

  return (
    <div className="structured-editor" id={id} aria-describedby={describedBy}>
      {items.length === 0 ? (
        <p className="structured-empty">{emptyText}</p>
      ) : (
        <ul className="structured-rows">
          {items.map((item, index) => {
            const error = errors?.[index];
            const errorId = `${base}-${String(index)}-error`;
            return (
              // Rows have no identity of their own: the index is the identity.
              <li key={index} className={cx('structured-row', error !== undefined && 'has-error')}>
                <div className="structured-cells">
                  <Input
                    ref={(element) => {
                      inputs.current[index] = element;
                    }}
                    type="text"
                    value={item}
                    inputMode={inputMode}
                    maxLength={maxLength ?? undefined}
                    aria-label={itemLabel(index)}
                    aria-invalid={error !== undefined ? true : undefined}
                    aria-describedby={error !== undefined ? errorId : undefined}
                    onChange={(event) => {
                      onChange(items.map((current, at) => (at === index ? event.target.value : current)));
                    }}
                  />
                  <IconButton
                    label={removeLabel(index)}
                    tone="danger"
                    onClick={() => {
                      onChange(items.filter((_, at) => at !== index));
                      pendingFocus.current = index < items.length - 1 ? index : index > 0 ? index - 1 : items.length;
                    }}
                  >
                    <Icon icon={Trash2} />
                  </IconButton>
                </div>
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
      )}
      <div className="structured-actions">
        <Button
          ref={addButton}
          variant="secondary"
          size="small"
          disabled={full}
          onClick={() => {
            onChange([...items, '']);
            pendingFocus.current = items.length;
          }}
        >
          <Icon icon={Plus} />
          {addLabel}
        </Button>
      </div>
    </div>
  );
}
