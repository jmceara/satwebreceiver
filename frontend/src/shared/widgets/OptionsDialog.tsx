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

