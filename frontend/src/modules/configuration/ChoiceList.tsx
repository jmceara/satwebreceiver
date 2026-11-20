// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../i18n/useI18n';

/** One thing to choose: its value, its name and a line of help. */
export interface Choice<V extends string> {
  readonly value: V;
  readonly label: string;
  readonly hint?: string | undefined;
}

/** A titled group of choices (for example *Images* and *Other*). */
export interface ChoiceGroup<V extends string> {
  readonly title?: string | undefined;
  readonly choices: readonly Choice<V>[];
}

interface ChoiceListProps<V extends string> {
  /** The groups, in the order shown. */
  readonly groups: readonly ChoiceGroup<V>[];
  /** What is chosen; empty is *All*. */
  readonly selected: readonly V[];
  readonly onChange: (selected: readonly V[]) => void;
  /** The label of the *All* checkbox. */
  readonly allLabel: string;
  readonly disabled?: boolean | undefined;
  /** Shown when there is nothing to choose from. */
  readonly emptyText?: string | undefined;
}

/**
 * A set chosen with checkboxes (task 257), with *All* first. Nothing chosen means all, so *All* is
 * checked exactly when nothing else is; choosing a value clears it, and clearing the last value
 * brings it back. Never typed.
 */
export function ChoiceList<V extends string>({
  groups,
  selected,
  onChange,
  allLabel,
  disabled,
  emptyText,
}: ChoiceListProps<V>) {
  const { t } = useI18n();
  const all = selected.length === 0;
  const count = groups.reduce((sum, group) => sum + group.choices.length, 0);
  const toggle = (value: V, on: boolean) => {
    const next = on ? [...selected, value] : selected.filter((item) => item !== value);
    onChange(next);
  };
  return (
    <div className="choice-list">
      <label className="kind-option">
        <input
          type="checkbox"
          checked={all}
          disabled={disabled === true || all}
          onChange={() => {
            onChange([]);
          }}
        />
        <span>{allLabel}</span>
      </label>
      {count === 0 && emptyText !== undefined && <p className="field-help">{emptyText}</p>}
      {groups.map((group, index) => (
        <div
          key={group.title ?? index}
          className="choice-group"
          role="group"
          aria-label={group.title ?? t('retention.form.choices')}
        >
          {group.title !== undefined && <p className="choice-group-title">{group.title}</p>}
          {group.choices.map((choice) => (
            <label key={choice.value} className="kind-option">
              <input
                type="checkbox"
                checked={selected.includes(choice.value)}
                disabled={disabled}
                onChange={(event) => {
                  toggle(choice.value, event.target.checked);
                }}
              />
              <span>
                {choice.label}
                {choice.hint !== undefined && <span className="field-help kind-help">{choice.hint}</span>}
              </span>
            </label>
          ))}
        </div>
      ))}
    </div>
  );
}
