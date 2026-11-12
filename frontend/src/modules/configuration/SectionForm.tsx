// SPDX-License-Identifier: GPL-3.0-or-later

import { useState, type SubmitEvent } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { ConfigField, ConfigSaved } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field, type FieldControlProps } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { Textarea } from '../../components/Textarea';
import { useToast } from '../../components/toastContext';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { fromDraft, optionOf, sameValue, toDraft, valueAt, type Draft } from './fieldModel';
import { issueMessage } from './issueMessage';

export type SectionApi = Pick<ApiClient, 'validateConfigSection' | 'saveConfigSection'>;

interface SectionFormProps {
  readonly section: string;
  readonly fields: readonly ConfigField[];
  /** The document the server sent. */
  readonly settings: Record<string, unknown>;
  /** Revision of that document: the save is refused when someone else saved since. */
  readonly revision: string;
  readonly api: SectionApi;
  readonly onSaved: (saved: ConfigSaved, values: Record<string, unknown>) => void;
  /** The server refused the save because the document changed meanwhile. */
  readonly onConflict: () => void;
}

const label = (field: ConfigField) => `configLabel.${field.key}` as TranslationKey;

/** Message of each way a draft cannot be read. */
const PARSE_PROBLEMS = {
  notInteger: 'configuration.notInteger',
  badOverride: 'configuration.badOverride',
  badSelection: 'configuration.badSelection',
  badFrequency: 'configuration.badFrequency',
  badJson: 'configuration.badJson',
} as const satisfies Record<string, TranslationKey>;

/** Kinds edited as several lines of text. */
const WIDE_KINDS: readonly string[] = [
  'networkList',
  'hostNameList',
  'profileOverrides',
  'satelliteSelection',
  'satelliteFrequencyOverrides',
  'sdrDevices',
  'sdrPlaybackFiles',
  'pipelineInstances',
];

/** The field a problem path belongs to: `network.allowedHosts[2]` belongs to `network.allowedHosts`. */
function fieldKey(path: string): string {
  const bracket = path.indexOf('[');
  return bracket === -1 ? path : path.slice(0, bracket);
}

/**
 * The form of one section, generated from the metadata the server sends: a control by field kind,
 * the unit, the range, the default with a reset, and the flags that tell what a change costs. The
 * server validates everything; this component only reads whole numbers and lists.
 */
export function SectionForm({ section, fields, settings, revision, api, onSaved, onConflict }: SectionFormProps) {
  const { t, setLanguage } = useI18n();
  const toasts = useToast();
  const [drafts, setDrafts] = useState<Record<string, Draft>>(() =>
    Object.fromEntries(fields.map((field) => [field.key, toDraft(field, valueAt(settings, field))])),
  );
  const [errors, setErrors] = useState<Record<string, string>>({});
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [pending, setPending] = useState<Record<string, unknown> | null>(null);

  const setDraft = (key: string, value: Draft) => {
    setDrafts((current) => ({ ...current, [key]: value }));
    setErrors((current) => Object.fromEntries(Object.entries(current).filter(([name]) => name !== key)));
  };

  /** The values of every field, or `null` after showing what could not be read. */
  const collect = (): Record<string, unknown> | null => {
    const values: Record<string, unknown> = {};
    const problems: Record<string, string> = {};
    for (const field of fields) {
      const parsed = fromDraft(field, drafts[field.key] ?? '');
      if (parsed.ok) values[optionOf(field)] = parsed.value;
      else problems[field.key] = t(PARSE_PROBLEMS[parsed.reason]);
    }
    setErrors(problems);
    return Object.keys(problems).length === 0 ? values : null;
  };

  const changed = (values: Record<string, unknown>) =>
    fields.filter((field) => !sameValue(values[optionOf(field)], valueAt(settings, field)));

  const showProblems = (list: readonly { path: string; message: string }[]) => {
    const known = new Set(fields.map((field) => field.key));
    const byField: Record<string, string> = {};
    const other: string[] = [];
    for (const problem of list) {
      const key = fieldKey(problem.path);
      if (known.has(key)) byField[key] ??= problem.message;
      else other.push(problem.message);
    }
    setErrors(byField);
    setFormError(other.length > 0 ? other.join(' ') : null);
  };

  const commit = async (values: Record<string, unknown>) => {
    setSaving(true);
    try {
      const saved = await api.saveConfigSection(section, values, revision);
      toasts.notify({ role: 'success', message: t('configuration.saved') });
      // The language applies at once, on this page and in every browser that opens the station.
      const language = values['language'];
      if (section === 'interface' && (language === 'en' || language === 'pt-BR')) setLanguage(language);
      onSaved(saved, values);
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        onConflict();
      } else if (isApiClientError(error) && error.fields.length > 0) {
        showProblems(
          error.fields.map((field) => ({
            path: field.field,
            message: issueMessage({ code: field.code }, t, field.message),
          })),
        );
      } else {
        setFormError(isApiClientError(error) ? error.message : t('configuration.saveFailed'));
      }
    } finally {
      setSaving(false);
    }
  };

  const submit = async (event: SubmitEvent) => {
    event.preventDefault();
    setFormError(null);
    const values = collect();
    if (values === null) return;
    setSaving(true);
    try {
      const report = await api.validateConfigSection(section, values);
      const blocking = report.issues.filter((issue) => issue.severity === 'error');
      if (blocking.length > 0) {
        showProblems(blocking.map((issue) => ({ path: issue.path, message: issueMessage(issue, t) })));
        return;
      }
    } catch (error) {
      setFormError(isApiClientError(error) ? error.message : t('configuration.saveFailed'));
      return;
    } finally {
      setSaving(false);
    }
    if (changed(values).some((field) => field.affectsReception)) {
      setPending(values);
      return;
    }
    await commit(values);
  };

  const control = (field: ConfigField, id: string, extra: FieldControlProps) => {
    const draft = drafts[field.key] ?? '';
    const text = typeof draft === 'string' ? draft : '';
    const onText = (value: string) => {
      setDraft(field.key, value);
    };
    switch (field.kind.type) {
      case 'enumeration':
        return (
          <Select {...extra} id={id} value={text} onChange={(event) => { onText(event.target.value); }}>
            {field.kind.values.map((value) => (
              <option key={value} value={value}>
                {value}
              </option>
            ))}
          </Select>
        );
      case 'integer':
        return (
          <Input
            {...extra}
            id={id}
            type="text"
            inputMode="numeric"
            value={text}
            onChange={(event) => { onText(event.target.value); }}
          />
        );
      case 'networkList':
      case 'hostNameList':
      case 'profileOverrides':
      case 'satelliteSelection':
      case 'satelliteFrequencyOverrides':
        return (
          <Textarea {...extra} id={id} rows={4} value={text} onChange={(event) => { onText(event.target.value); }} />
        );
      case 'sdrDevices':
      case 'sdrPlaybackFiles':
      case 'pipelineInstances':
        return (
          <Textarea {...extra} id={id} rows={10} value={text} onChange={(event) => { onText(event.target.value); }} />
        );
      case 'boolean':
      case 'path':
      case 'ipAddress':
        return <Input {...extra} id={id} type="text" value={text} onChange={(event) => { onText(event.target.value); }} />;
    }
  };

  return (
    <form onSubmit={(event) => void submit(event)} noValidate>
      {formError !== null && (
        <Alert tone="error" title={t('configuration.notSaved')}>
          {formError}
        </Alert>
      )}
      <FormGrid>
        {fields.map((field) => {
          const flag = field.affectsReception
            ? ({ kind: 'reception', text: t('configuration.affectsReception') } as const)
            : field.restartRequired
              ? ({ kind: 'restart', text: t('configuration.needsRestart') } as const)
              : undefined;
          const range =
            field.minimum !== null && field.maximum !== null
              ? t('configuration.range', { minimum: field.minimum, maximum: field.maximum })
              : null;
          const unit = field.unit === null ? null : t('configuration.unit', { unit: field.unit });
          const help = [t(field.descriptionKey as TranslationKey), range, unit].filter((part) => part !== null).join(' ');
          if (field.kind.type === 'boolean') {
            const draft = drafts[field.key] === true;
            return (
              <div key={field.key} className="field field-full">
                <Switch
                  label={t(label(field))}
                  help={help}
                  checked={draft}
                  onChange={(event) => {
                    setDraft(field.key, event.target.checked);
                  }}
                />
                {flag !== undefined && <span className="field-help">{flag.text}</span>}
                <ResetButton
                  field={field}
                  onReset={() => {
                    setDraft(field.key, toDraft(field, field.default));
                  }}
                />
              </div>
            );
          }
          return (
            <Field
              key={field.key}
              label={t(label(field))}
              help={help}
              error={errors[field.key]}
              flag={flag}
              wide={WIDE_KINDS.includes(field.kind.type)}
            >
              {(controlProps) => (
                <>
                  {control(field, controlProps.id, controlProps)}
                  <ResetButton
                    field={field}
                    onReset={() => {
                      setDraft(field.key, toDraft(field, field.default));
                    }}
                  />
                </>
              )}
            </Field>
          );
        })}
      </FormGrid>
      <div className="form-actions">
        <Button type="submit" variant="primary" disabled={saving}>
          {t('configuration.save')}
        </Button>
      </div>
      <ConfirmDialog
        open={pending !== null}
        tone="neutral"
        title={t('configuration.confirmReceptionTitle')}
        message={t('configuration.confirmReceptionText')}
        confirmLabel={t('configuration.confirmSave')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setPending(null);
        }}
        onConfirm={() => {
          const values = pending;
          setPending(null);
          if (values !== null) void commit(values);
        }}
      />
    </form>
  );
}

function ResetButton({ field, onReset }: { readonly field: ConfigField; readonly onReset: () => void }) {
  const { t } = useI18n();
  return (
    <Button type="button" variant="ghost" size="small" onClick={onReset} aria-label={t('configuration.resetField', { name: t(label(field)) })}>
      {t('configuration.reset')}
    </Button>
  );
}
