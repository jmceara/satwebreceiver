// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { normalizeOptions } from './registry';
import { useSeriesChoices, type SeriesChoice } from './seriesChoices';
import { SERIES_PATTERN, type OptionField, type OptionValue, type WidgetDefinition, type WidgetOptions } from './types';

function listOf(value: OptionValue | undefined): string {
  return Array.isArray(value) ? value.join(', ') : '';
}

function parseList(text: string): string[] {
  return text
    .split(',')
    .map((part) => part.trim())
    .filter((part) => part !== '');
}

/** The group of a measurement name: what comes before the first dot. */
function groupOf(name: string): string {
  const dot = name.indexOf('.');
  return dot < 0 ? name : name.slice(0, dot);
}

function labelOf(choice: SeriesChoice): string {
  return choice.unit === '' || choice.unit === 'text' ? choice.name : `${choice.name} (${choice.unit})`;
}

/** One measurement out of the real series list; a value kept from before that the station no longer lists stays selectable. */
function SeriesSelect({
  label,
  choices,
  value,
  onChange,
}: {
  readonly label: string;
  readonly choices: readonly SeriesChoice[];
  readonly value: string;
  readonly onChange: (value: string) => void;
}) {
  const { t } = useI18n();
  const known = choices.some((choice) => choice.name === value);
  const groups = new Map<string, SeriesChoice[]>();
  for (const choice of choices) groups.set(groupOf(choice.name), [...(groups.get(groupOf(choice.name)) ?? []), choice]);
  return (
    <Field label={label}>
      {(control) => (
        <Select
          {...control}
          value={value}
          onChange={(event) => {
            onChange(event.target.value);
          }}
        >
          {!known && value !== '' && <option value={value}>{t('widgets.options.seriesNotKept', { name: value })}</option>}
          {[...groups].map(([group, entries]) => (
            <optgroup key={group} label={group}>
              {entries.map((choice) => (
                <option key={choice.name} value={choice.name}>
                  {labelOf(choice)}
                </option>
              ))}
            </optgroup>
          ))}
        </Select>
      )}
    </Field>
  );
}

/** Up to `max` measurements out of the real series list, with a search. */
function SeriesChecklist({
  label,
  choices,
  value,
  max,
  onChange,
}: {
  readonly label: string;
  readonly choices: readonly SeriesChoice[];
  readonly value: readonly string[];
  readonly max: number;
  readonly onChange: (value: readonly string[]) => void;
}) {
  const { t } = useI18n();
  const [search, setSearch] = useState('');
  const needle = search.trim().toLowerCase();
  const shown = choices.filter((choice) => needle === '' || choice.name.includes(needle));
  const full = value.length >= max;
  return (
    <fieldset className="widget-checklist">
      <legend>{label}</legend>
      <Field label={t('widgets.options.seriesSearch')}>
        {(control) => (
          <Input
            {...control}
            type="search"
            value={search}
            spellCheck={false}
            autoCapitalize="none"
            onChange={(event) => {
              setSearch(event.target.value);
            }}
          />
        )}
      </Field>
      <p className="field-help" role="status">
        {t('widgets.options.seriesCount', { count: value.length, max })}
      </p>
      <div className="widget-checklist-items">
        {shown.length === 0 && <p className="field-help">{t('widgets.options.seriesNoMatch')}</p>}
        {shown.map((choice) => {
          const checked = value.includes(choice.name);
          return (
            <label key={choice.name} className="widget-check">
              <input
                type="checkbox"
                checked={checked}
                disabled={!checked && full}
                onChange={() => {
                  onChange(checked ? value.filter((name) => name !== choice.name) : [...value, choice.name]);
                }}
              />
              <span>{labelOf(choice)}</span>
            </label>
          );
        })}
      </div>
    </fieldset>
  );
}

/** The per-widget options panel, built from the option schema of the registry. */
export function OptionsDialog({
  title,
  definition,
  options,
  onApply,
  onClose,
}: {
  readonly title: string;
  readonly definition: WidgetDefinition<never>;
  readonly options: WidgetOptions;
  readonly onApply: (options: WidgetOptions) => void;
  readonly onClose: () => void;
}) {
  const { t } = useI18n();
  const seriesChoices = useSeriesChoices();
  const chooser = seriesChoices?.status === 'ready' ? seriesChoices.series : null;
  const [values, setValues] = useState<WidgetOptions>(() => normalizeOptions(definition, options));
  const [texts, setTexts] = useState<Readonly<Record<string, string>>>(() =>
    Object.fromEntries(
      definition.options.map((field) => [
        field.key,
        field.kind === 'seriesList' ? listOf(options[field.key]) : field.kind === 'series' ? String(options[field.key] ?? '') : '',
      ]),
    ),
  );

  function set(key: string, value: OptionValue) {
    setValues((current) => ({ ...current, [key]: value }));
  }

  function invalid(field: OptionField): boolean {
    if (chooser !== null) return false;
    const text = texts[field.key] ?? '';
    if (field.kind === 'series') return text !== '' && !SERIES_PATTERN.test(text);
    if (field.kind === 'seriesList') {
      const names = parseList(text);
      return names.length > field.max || names.some((name) => !SERIES_PATTERN.test(name));
    }
    return false;
  }

  const blocked = definition.options.some(invalid);

  function apply() {
    const result: Record<string, OptionValue> = { ...values };
    for (const field of definition.options) {
      const text = texts[field.key] ?? '';
      if (chooser !== null) continue;
      if (field.kind === 'series') result[field.key] = text === '' ? field.default : text;
      if (field.kind === 'seriesList') result[field.key] = parseList(text);
    }
    onApply(normalizeOptions(definition, result));
  }

  return (
    <Modal
      open
      title={t('widgets.options.title', { title })}
      closeLabel={t('common.close')}
      onClose={onClose}
      size="small"
      footer={
        <>
          <Button onClick={onClose}>{t('common.cancel')}</Button>
          <Button variant="primary" disabled={blocked || definition.options.length === 0} onClick={apply}>
            {t('widgets.options.apply')}
          </Button>
        </>
      }
    >
      {definition.options.length === 0 && <p>{t('widgets.options.none')}</p>}
      <div className="widget-options">
        {definition.options.map((field) => {
          const label = t(field.labelKey);
          switch (field.kind) {
            case 'choice':
              return (
                <Field key={field.key} label={label}>
                  {(control) => (
                    <Select
                      {...control}
                      value={String(values[field.key] ?? field.default)}
                      onChange={(event) => {
                        set(field.key, event.target.value);
                      }}
                    >
                      {field.choices.map((choice) => (
                        <option key={choice.value} value={choice.value}>
                          {t(choice.labelKey)}
                        </option>
                      ))}
                    </Select>
                  )}
                </Field>
              );
            case 'flag':
              return (
                <Switch
                  key={field.key}
                  label={label}
                  checked={values[field.key] === true}
                  onChange={(event) => {
                    set(field.key, event.target.checked);
                  }}
                />
              );
            case 'number':
              return (
                <Field key={field.key} label={label}>
                  {(control) => (
                    <Input
                      {...control}
                      type="number"
                      min={field.min}
                      max={field.max}
                      value={String(values[field.key] ?? field.default)}
                      onChange={(event) => {
                        set(field.key, Number(event.target.value));
                      }}
                    />
                  )}
                </Field>
              );
            case 'series':
            case 'seriesList':
              if (chooser !== null && field.kind === 'series') {
                return (
                  <SeriesSelect
                    key={field.key}
                    label={label}
                    choices={chooser}
                    value={String(values[field.key] ?? field.default)}
                    onChange={(next) => {
                      set(field.key, next);
                    }}
                  />
                );
              }
              if (chooser !== null && field.kind === 'seriesList') {
                const current = values[field.key];
                return (
                  <SeriesChecklist
                    key={field.key}
                    label={label}
                    choices={chooser}
                    value={Array.isArray(current) ? current : []}
                    max={field.max}
                    onChange={(next) => {
                      set(field.key, next);
                    }}
                  />
                );
              }
              return (
                <Field
                  key={field.key}
                  label={label}
                  help={field.kind === 'seriesList' ? t('widgets.options.seriesList', { max: field.max }) : undefined}
                  error={invalid(field) ? t('widgets.options.seriesInvalid') : undefined}
                >
                  {(control) => (
                    <Input
                      {...control}
                      value={texts[field.key] ?? ''}
                      spellCheck={false}
                      autoCapitalize="none"
                      onChange={(event) => {
                        setTexts((current) => ({ ...current, [field.key]: event.target.value }));
                      }}
                    />
                  )}
                </Field>
              );
          }
        })}
      </div>
    </Modal>
  );
}

