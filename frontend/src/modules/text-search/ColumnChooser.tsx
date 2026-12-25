// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, Columns3, RotateCcw } from 'lucide-react';
import { useEffect, useId, useRef, useState } from 'react';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { useI18n } from '../../i18n/useI18n';
import { moveColumn } from './filterTree';
import { useFieldLabel } from './labels';
import type { CatalogField, CatalogSource } from './textSearchApi';

interface ColumnChooserProps {
  readonly source: CatalogSource;
  /** The columns shown, in order. */
  readonly columns: readonly string[];
  readonly onChange: (columns: readonly string[]) => void;
  /** Back to the default columns of the source. */
  readonly onReset: () => void;
}

/**
 * The column chooser (task 379): every selectable field with a check box to show or hide it, and for
 * the shown ones two buttons that move the column up or down (no drag is needed: the buttons are the
 * keyboard way and they work on a touch screen). The last column cannot be hidden: a table with no
 * column says nothing. The choice is remembered by the page for each source.
 */
export function ColumnChooser({ source, columns, onChange, onReset }: ColumnChooserProps) {
  const { t } = useI18n();
  const label = useFieldLabel();
  const [open, setOpen] = useState(false);
  const panel = useId();
  const box = useRef<HTMLDivElement>(null);
  // A field that is shown or hidden goes to the other list: the focus goes with it, or the keyboard would start again at the top.
  const moved = useRef<string | null>(null);
  useEffect(() => {
    if (moved.current === null) return;
    box.current?.querySelector<HTMLElement>(`[data-field="${moved.current}"]`)?.focus();
    moved.current = null;
  }, [columns]);
  const fields = source.fields.filter((f) => f.selectable);
  const byKey = new Map(fields.map((f) => [f.key, f]));
  const shown = columns.map((key) => byKey.get(key)).filter((f): f is CatalogField => f !== undefined);
  const hidden = fields.filter((f) => !columns.includes(f.key));
  return (
    <div className="ts-columns">
      <Button
        size="small"
        aria-expanded={open}
        aria-controls={panel}
        onClick={() => {
          setOpen((value) => !value);
        }}
      >
        <Icon icon={Columns3} />
        {t('textSearch.columns.button', { count: shown.length })}
      </Button>
      {open && (
        <div ref={box} className="ts-columns-panel" id={panel} role="group" aria-label={t('textSearch.columns.title')}>
          <p className="field-help">{t('textSearch.columns.help')}</p>
          <ol className="ts-column-list" aria-label={t('textSearch.columns.shown')}>
            {shown.map((field, index) => (
              <li key={field.key}>
                <label className="ts-check">
                  <input
                    type="checkbox"
                    data-field={field.key}
                    checked
                    disabled={shown.length === 1}
                    onChange={() => {
                      moved.current = field.key;
                      onChange(columns.filter((key) => key !== field.key));
                    }}
                  />
                  {label(field)}
                </label>
                <IconButton
                  label={t('textSearch.columns.up', { name: label(field) })}
                  disabled={index === 0}
                  onClick={() => {
                    onChange(moveColumn(columns, field.key, -1));
                  }}
                >
                  <Icon icon={ArrowUp} />
                </IconButton>
                <IconButton
                  label={t('textSearch.columns.down', { name: label(field) })}
                  disabled={index === shown.length - 1}
                  onClick={() => {
                    onChange(moveColumn(columns, field.key, 1));
                  }}
                >
                  <Icon icon={ArrowDown} />
                </IconButton>
              </li>
            ))}
          </ol>
          {hidden.length > 0 && (
            <ul className="ts-column-list" aria-label={t('textSearch.columns.hidden')}>
              {hidden.map((field) => (
                <li key={field.key}>
                  <label className="ts-check">
                    <input
                      type="checkbox"
                      data-field={field.key}
                      checked={false}
                      onChange={() => {
                        moved.current = field.key;
                        onChange([...columns, field.key]);
                      }}
                    />
                    {label(field)}
                  </label>
                </li>
              ))}
            </ul>
          )}
          <Button size="small" variant="ghost" onClick={onReset}>
            <Icon icon={RotateCcw} />
            {t('textSearch.columns.reset')}
          </Button>
        </div>
      )}
    </div>
  );
}
