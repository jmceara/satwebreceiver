// SPDX-License-Identifier: GPL-3.0-or-later

import type { PipelineParameter, PipelineStage, StandardStateName } from '../../api/types';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { type Draft, draftKey, draftOf, isLocked, type Problem } from './parameters';

interface ParameterFieldsProps {
  readonly stage: PipelineStage;
  readonly state: StandardStateName;
  readonly drafts: Readonly<Record<string, Draft>>;
  readonly problems: ReadonlyMap<string, Problem>;
  /** A request is running: nothing can be edited. */
  readonly busy: boolean;
  readonly onChange: (key: string, draft: Draft) => void;
  /**
   * When given, a parameter that differs from its default offers "reset to default" (the instance
   * editor, task 207); the Pipeline Manager edits the values in effect and gives none.
   */
  readonly onReset?: ((parameter: PipelineParameter) => void) | undefined;
}

/** The text that describes a parameter: its translation, or the last segment of its key. */
function useDescription(): (parameter: PipelineParameter) => string {
  const { t, has } = useI18n();
  return (parameter) =>
    has(parameter.descriptionKey)
      ? t(parameter.descriptionKey as TranslationKey)
      : (parameter.descriptionKey.split('.').pop() ?? parameter.descriptionKey);
}

/**
 * The form of one stage, generated from the descriptors of its parameters: a switch for a boolean,
 * a number field with its limits and unit for a number, a list for an enumeration and a text field
 * with its length limit for a text. A parameter that needs a restart is locked while the instance
 * runs.
 */
export function ParameterFields({ stage, state, drafts, problems, busy, onChange, onReset }: ParameterFieldsProps) {
  const { t, formatNumber } = useI18n();
  const describe = useDescription();

  const problemText = (parameter: PipelineParameter, problem: Problem | undefined): string | undefined => {
    switch (problem) {
      case undefined:
        return undefined;
      case 'notNumber':
        return t('pipelines.notNumber');
      case 'notWhole':
        return t('pipelines.notWhole');
      case 'range': {
        const { kind } = parameter;
        if (kind.type !== 'integer' && kind.type !== 'float') return undefined;
        return t('pipelines.range', { min: formatNumber(kind.min), max: formatNumber(kind.max) });
      }
    }
  };

  return (
    <FormGrid>
      {stage.parameters.map((parameter) => {
        const id = draftKey(stage.id, parameter.key);
        const locked = isLocked(parameter, state);
        const disabled = locked || busy;
        const draft = drafts[id] ?? draftOf(parameter);
        const label = parameter.unit === null ? parameter.key : `${parameter.key} (${parameter.unit})`;
        const description = describe(parameter);
        const help = description === parameter.key ? undefined : description;
        const flag = locked ? { kind: 'restart' as const, text: t('pipelines.afterRestart') } : undefined;
        const { kind } = parameter;
        const reset =
          onReset !== undefined && String(draft) !== String(parameter.default) ? (
            <Button
              type="button"
              variant="ghost"
              size="small"
              disabled={disabled}
              onClick={() => {
                onReset(parameter);
              }}
              aria-label={t('pipelines.resetParameter', { name: parameter.key })}
            >
              {t('pipelines.resetToDefault')}
            </Button>
          ) : null;

        if (kind.type === 'boolean') {
          const hint = locked ? t('pipelines.afterRestart') : undefined;
          const text = [help, hint].filter((part): part is string => part !== undefined).join(' · ');
          return (
            <div key={id} className="field">
              <Switch
                label={label}
                help={text === '' ? undefined : text}
                checked={draft === true}
                disabled={disabled}
                onChange={(event) => {
                  onChange(id, event.target.checked);
                }}
              />
              {reset}
            </div>
          );
        }
        return (
          <Field key={id} label={label} help={help} flag={flag} error={problemText(parameter, problems.get(id))}>
            {(control) => (
              <>
                {(() => {
              switch (kind.type) {
                case 'enumeration':
                  return (
                    <Select
                      {...control}
                      value={String(draft)}
                      disabled={disabled}
                      onChange={(event) => {
                        onChange(id, event.target.value);
                      }}
                    >
                      {kind.choices.map((choice) => (
                        <option key={choice} value={choice}>
                          {choice}
                        </option>
                      ))}
                    </Select>
                  );
                case 'text':
                  return (
                    <Input
                      {...control}
                      type="text"
                      maxLength={kind.maxLen}
                      value={String(draft)}
                      disabled={disabled}
                      onChange={(event) => {
                        onChange(id, event.target.value);
                      }}
                    />
                  );
                default:
                  return (
                    <Input
                      {...control}
                      type="number"
                      inputMode="decimal"
                      min={kind.min}
                      max={kind.max}
                      step={kind.type === 'integer' ? kind.step : 'any'}
                      value={String(draft)}
                      disabled={disabled}
                      onChange={(event) => {
                        onChange(id, event.target.value);
                      }}
                    />
                  );
              }
                })()}
                {reset}
              </>
            )}
          </Field>
        );
      })}
    </FormGrid>
  );
}
