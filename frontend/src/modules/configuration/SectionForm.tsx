// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert } from 'lucide-react';
import { useEffect, useRef, useState, type ReactNode, type SubmitEvent } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { ConfigField, ConfigSaved } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { cx } from '../../components/cx';
import { Field, type FieldControlProps } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useToast } from '../../components/toastContext';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import {
  editorOf,
  keptHidden,
  fromDraft,
  locateDetail,
  locateProblem,
  optionOf,
  sameValue,
  toDraft,
  valueAt,
  type Draft,
  type MapRow,
  type ParseReason,
} from './fieldModel';
import { issueMessage } from './issueMessage';
import { FormActions } from './FormActions';
import { KEEP_ONLY_IMAGES_KEY, KeptKindsField, isKeptKind } from './KeptKindsField';
import type { InstanceApi } from './ReceptionDialog';
import type { EntriesJson } from './sdrEntry';
import { ListField, MapField, useChoiceData, type ChoiceApi } from './StructuredField';

export type SectionApi = Pick<ApiClient, 'validateConfigSection' | 'saveConfigSection'> &
  Pick<ApiClient, 'getSdrDevices' | 'rescanSdrDevices' | 'getSdrCapabilities' | 'probeSdrDevice' | 'testRemoteSource'> &
  InstanceApi &
  ChoiceApi;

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
  /**
   * Whether an option is shown (the interface mode, ADR-026); all are by default. A hidden option
   * keeps its stored value and is saved with the section, and it is shown again whenever it has a
   * problem, so the Simple mode never hides an error.
   */
  readonly shown?: ((key: string) => boolean) | undefined;
  /** Panels of the fields that have one, by field key (the public gallery of the Images section). */
  readonly panels?: FieldPanels | undefined;
}

/**
 * A panel that edits a structured field inside the form (task 390): it receives the field's draft and reports a new
 * one, so the page's Save stores it with the other options. A field without a panel is kept as it is.
 */
export interface FieldPanelProps {
  readonly value: EntriesJson;
  readonly onChange: (value: EntriesJson) => void;
  /** The problem of the field, from reading it or from the server. */
  readonly error: string | undefined;
  /** The problems of the server inside the field, by their path in it (`products`, `maxAgeDays`). */
  readonly details?: Readonly<Record<string, string>> | undefined;
}

export type FieldPanels = Readonly<Record<string, (props: FieldPanelProps) => ReactNode>>;

/** The receivers, remote sources and raw IQ files, which the Receivers screen edits. */
const isReceiverField = (field: ConfigField) => ['sdrDevices', 'remoteSources', 'playbackFiles'].includes(editorOf(field));

const label = (field: ConfigField) => `configLabel.${field.key}` as TranslationKey;

/** Message of each way a draft, or one of its rows, cannot be read. */
const PARSE_PROBLEMS = {
  notInteger: 'configuration.notInteger',
  emptyRow: 'configuration.parse.emptyRow',
  missingKey: 'configuration.parse.missingKey',
  missingValue: 'configuration.parse.missingValue',
  duplicateKey: 'configuration.parse.duplicateKey',
  badFrequency: 'configuration.parse.badFrequency',
  incompleteDevice: 'configuration.parse.incompleteDevice',
  missingName: 'configuration.parse.missingName',
  duplicateName: 'configuration.parse.duplicateName',
  missingPath: 'configuration.parse.missingPath',
  missingRate: 'configuration.parse.missingRate',
  missingFrequency: 'configuration.parse.missingFrequency',
  missingPlugin: 'configuration.parse.missingPlugin',
  missingPipeline: 'configuration.parse.missingPipeline',
  missingSource: 'configuration.parse.missingSource',
  badParameter: 'configuration.parse.badParameter',
  missingSourceId: 'configuration.parse.missingSourceId',
  duplicateSourceId: 'configuration.parse.duplicateSourceId',
  missingSourceName: 'configuration.parse.missingSourceName',
  missingHost: 'configuration.parse.missingHost',
  badPort: 'configuration.parse.badPort',
  badSeconds: 'configuration.parse.badSeconds',
  badDays: 'publicGalleryAdmin.daysInvalid',
  badMetrics: 'metricsHistory.invalid',
} as const satisfies Record<ParseReason, TranslationKey>;

/** The problems of one field: of the whole field and of its rows (lists and maps). */
interface FieldErrors {
  readonly field?: string | undefined;
  readonly rows: Readonly<Record<number, string>>;
  /** Problems inside an entry the field edits whole (SDR devices), by their path in the field. */
  readonly details?: Readonly<Record<string, string>> | undefined;
}

const NO_ROWS: Readonly<Record<number, string>> = {};

/**
 * The form of one section, generated from the metadata the server sends: a control by field kind,
 * the unit, the range, the default with a reset, and the flags that tell what a change costs. The
 * server validates everything; this component only reads whole numbers and lists.
 */
export function SectionForm({
  section,
  fields,
  settings,
  revision,
  api,
  onSaved,
  onConflict,
  shown,
  panels,
}: SectionFormProps) {
  const { t, setLanguage } = useI18n();
  const toasts = useToast();
  const [drafts, setDrafts] = useState<Record<string, Draft>>(() =>
    Object.fromEntries(fields.map((field) => [field.key, toDraft(field, valueAt(settings, field))])),
  );
  const [errors, setErrors] = useState<Record<string, FieldErrors>>({});
  const choices = useChoiceData(api, fields);
  const [formError, setFormError] = useState<string | null>(null);
  const [saving, setSaving] = useState(false);
  const [pending, setPending] = useState<Record<string, unknown> | null>(null);
  const formRef = useRef<HTMLFormElement>(null);
  /** How many saves were refused: each one brings the first problem into view. */
  const [refusals, setRefusals] = useState(0);

  // Save is at the end of the page and the problem can be far above it.
  useEffect(() => {
    if (refusals === 0) return;
    const form = formRef.current;
    const first = form?.querySelector<HTMLElement>('[aria-invalid="true"]') ?? form?.querySelector<HTMLElement>('.field-error, .alert');
    if (first == null) return;
    first.focus({ preventScroll: true });
    if (typeof first.scrollIntoView === 'function') first.scrollIntoView({ block: 'center' });
  }, [refusals]);

  /** Says that nothing was saved, and why, where the person pressed Save (task 447). */
  const refuse = (reason: string) => {
    toasts.notify({ role: 'error', message: t('configuration.notSavedReason', { reason }) });
    setRefusals((count) => count + 1);
  };

  const setDraft = (key: string, value: Draft) => {
    setDrafts((current) => ({ ...current, [key]: value }));
    setErrors((current) => Object.fromEntries(Object.entries(current).filter(([name]) => name !== key)));
  };

  /** The values of every field, or `null` after showing what could not be read. */
  const collect = (): Record<string, unknown> | null => {
    const values: Record<string, unknown> = {};
    const problems: Record<string, FieldErrors> = {};
    for (const field of fields) {
      const parsed = fromDraft(field, drafts[field.key] ?? '');
      if (parsed.ok) {
        values[optionOf(field)] = parsed.value;
        continue;
      }
      const rows: Record<number, string> = {};
      let message: string | undefined;
      for (const problem of parsed.problems) {
        const text = t(PARSE_PROBLEMS[problem.reason]);
        if (problem.row === null) message ??= text;
        else rows[problem.row] ??= text;
      }
      problems[field.key] = { field: message, rows };
    }
    setErrors(problems);
    const first = Object.values(problems)[0];
    if (first === undefined) return values;
    refuse(first.field ?? Object.values(first.rows)[0] ?? t('configuration.parse.rowProblems'));
    return null;
  };

  const changed = (values: Record<string, unknown>) =>
    fields.filter((field) => !sameValue(values[optionOf(field)], valueAt(settings, field)));

  // How many options hold something else than what the station has: the person is told before leaving the page.
  const unsaved = fields.filter((field) => JSON.stringify(drafts[field.key]) !== JSON.stringify(toDraft(field, valueAt(settings, field)))).length;

  /** Puts each problem of the server on the field and row that caused it. */
  const showProblems = (list: readonly { path: string; message: string }[]) => {
    const byField: Record<string, { field?: string; rows: Record<number, string>; details: Record<string, string> }> = {};
    const other: string[] = [];
    for (const problem of list) {
      const detail = locateDetail(problem.path, fields);
      if (detail !== null) {
        const entry = (byField[detail.field] ??= { rows: {}, details: {} });
        entry.details[detail.sub] ??= problem.message;
        entry.field ??= t('configuration.parse.rowProblems');
        continue;
      }
      const place = locateProblem(problem.path, fields, drafts);
      if (place === null) {
        other.push(problem.message);
        continue;
      }
      // A field the form keeps without drawing has no place for its problem: it is said above the form.
      if (fields.some((field) => field.key === place.field && keptHidden(field))) {
        other.push(problem.message);
        continue;
      }
      const entry = (byField[place.field] ??= { rows: {}, details: {} });
      if (place.row === null) entry.field ??= problem.message;
      else entry.rows[place.row] ??= problem.message;
    }
    setErrors(byField);
    setFormError(other.length > 0 ? other.join(' ') : null);
    refuse(list[0]?.message ?? t('configuration.saveFailed'));
  };

  /** A save the station did not answer or refused as a whole. */
  const failed = (error: unknown) => {
    const reason = isApiClientError(error) ? error.message : t('configuration.saveFailed');
    setFormError(reason);
    refuse(reason);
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
        failed(error);
      }
    } finally {
      setSaving(false);
    }
  };

  // The receivers, remote sources and raw IQ files of the SDR section are edited in Receivers (task 328): nothing
  // stands in their place but a problem the server still reports, shown at the first of them the mode shows.
  const visible = (field: ConfigField) => shown === undefined || shown(field.key) || errors[field.key] !== undefined;
  const devicesField = fields.find((field) => editorOf(field) === 'sdrDevices');
  const remoteField = fields.find((field) => editorOf(field) === 'remoteSources');
  const receiversAt =
    devicesField !== undefined && visible(devicesField)
      ? devicesField.key
      : remoteField !== undefined && visible(remoteField)
        ? remoteField.key
        : null;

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
      failed(error);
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
    const rowErrors = errors[field.key]?.rows ?? NO_ROWS;
    const group = { id, 'aria-describedby': extra['aria-describedby'] };
    switch (editorOf(field)) {
      case 'list':
        return (
          <ListField
            field={field}
            control={group}
            rows={Array.isArray(draft) ? (draft as readonly string[]) : []}
            onChange={(rows) => {
              setDraft(field.key, rows);
            }}
            errors={rowErrors}
          />
        );
      case 'map':
        return (
          <MapField
            field={field}
            control={group}
            rows={Array.isArray(draft) ? (draft as readonly MapRow[]) : []}
            onChange={(rows) => {
              setDraft(field.key, rows);
            }}
            errors={rowErrors}
            choices={choices}
          />
        );
      case 'sdrDevices':
      case 'remoteSources':
      case 'playbackFiles':
        // Edited in Receivers, with the receivers (task 328); the document keeps the files as they are.
        return null;
      case 'pipelineInstances':
        // Edited in the Pipeline Manager (task 330); the document keeps the instances as they are.
        return null;
      case 'publicGallery':
      case 'watermark':
      case 'metricsHistory':
        // Rendered by their panels, in the loop below.
        return null;
      case 'retention':
        // Shown by the retention panel of the section, never as a control of this form.
        return null;
      case 'unavailable':
        // The server did not describe the option well enough for a control: say so, change nothing.
        return (
          <Alert tone="attention" title={t('configuration.unavailableTitle')}>
            {t('configuration.unavailableText')}
          </Alert>
        );
      case 'scalar':
        break;
    }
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
      case 'sdrDevices':
      case 'sdrPlaybackFiles':
      case 'sdrRemoteSources':
      case 'pipelineInstances':
      case 'retentionPolicies':
      case 'enhancementRules':
      case 'qualityHistory':
      case 'metricsHistory':
      case 'alertRules':
      case 'alertNoise':
      case 'alertChannels':
      case 'publicGallery':
      case 'watermark':
      case 'station':
      case 'antennaUnit':
      case 'pointing':
      case 'orbitalData':
        // Structured kinds are handled by their editors above; none is ever edited as text.
        return null;
      case 'boolean':
      case 'path':
      case 'text':
      case 'ipAddress':
        return <Input {...extra} id={id} type="text" value={text} onChange={(event) => { onText(event.target.value); }} />;
    }
  };

  return (
    <form ref={formRef} id={`config-form-${section}`} onSubmit={(event) => void submit(event)} noValidate>
      {formError !== null && (
        <Alert tone="error" title={t('configuration.notSaved')}>
          {formError}
        </Alert>
      )}
      <FormGrid>
        {fields.map((field) => {
          // The retention policies are edited by their panel; the form keeps them as they are.
          if (keptHidden(field)) return null;
          if (editorOf(field) === 'publicGallery' || editorOf(field) === 'watermark' || editorOf(field) === 'metricsHistory') {
            const panel = panels?.[field.key];
            const draft = drafts[field.key];
            if (panel === undefined || typeof draft !== 'object' || Array.isArray(draft)) return null;
            return (
              <div key={field.key} className="field field-full">
                {panel({
                  value: draft as EntriesJson,
                  onChange: (value) => {
                    setDraft(field.key, value);
                  },
                  error: errors[field.key]?.field,
                  details: errors[field.key]?.details,
                })}
              </div>
            );
          }
          if (shown !== undefined && !shown(field.key) && errors[field.key] === undefined) return null;
          // The kinds stored (task 255) are one list of checkboxes, at the place of the first one.
          if (isKeptKind(field.key)) {
            const kinds = fields.filter(
              (kind) => isKeptKind(kind.key) && (shown === undefined || shown(kind.key) || errors[kind.key] !== undefined),
            );
            if (kinds[0]?.key !== field.key) return null;
            return (
              <KeptKindsField
                key="kept-kinds"
                fields={kinds}
                checked={(key) => drafts[key] === true}
                onChange={(key, value) => {
                  setDraft(key, value);
                }}
                imagesOnly={drafts[KEEP_ONLY_IMAGES_KEY] === true}
                errorOf={(key) => errors[key]?.field}
              />
            );
          }
          if (isReceiverField(field)) {
            if (field.key !== receiversAt) return null;
            // The problems of all three, with those inside their entries, stand at the one place.
            const problems = fields.filter(isReceiverField).flatMap((receiver) => {
              const found = errors[receiver.key];
              if (found?.field === undefined) return [];
              return [{ key: receiver.key, text: [found.field, ...Object.values(found.details ?? {})].join(' ') }];
            });
            if (problems.length === 0) return null;
            return (
              <div key="receivers" className="field field-full">
                {problems.map((problem) => (
                  <p key={problem.key} className="field-error">
                    <Icon icon={CircleAlert} />
                    {problem.text}
                  </p>
                ))}
              </div>
            );
          }
          const flag = field.affectsReception
            ? ({ kind: 'reception', text: t('configuration.affectsReception') } as const)
            : field.restartRequired
              ? ({ kind: 'restart', text: t('configuration.needsRestart') } as const)
              : undefined;
          const editor = editorOf(field);
          // A list or a table shows the unit and range of its values on each row.
          const scalar = editor === 'scalar';
          const range =
            scalar && field.minimum !== null && field.maximum !== null
              ? t('configuration.range', { minimum: field.minimum, maximum: field.maximum })
              : null;
          const unit = !scalar || field.unit === null ? null : t('configuration.unit', { unit: field.unit });
          const help = [t(field.descriptionKey as TranslationKey), range, unit].filter((part) => part !== null).join(' ');
          if (field.kind.type === 'boolean') {
            const draft = drafts[field.key] === true;
            return (
              <div key={field.key} className={cx('field', 'field-full', errors[field.key] !== undefined && 'has-error')}>
                <Switch
                  label={t(label(field))}
                  help={help}
                  error={errors[field.key]?.field}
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
          const fieldErrors = errors[field.key];
          const rowProblems = fieldErrors !== undefined && Object.keys(fieldErrors.rows).length > 0;
          return (
            <Field
              key={field.key}
              label={t(label(field))}
              help={help}
              error={fieldErrors?.field ?? (rowProblems ? t('configuration.parse.rowProblems') : undefined)}
              flag={flag}
              wide={editor !== 'scalar'}
              group={
                editor === 'list' ||
                editor === 'map' ||
                editor === 'sdrDevices' ||
                editor === 'playbackFiles' ||
                editor === 'remoteSources' ||
                editor === 'pipelineInstances'
              }
            >
              {(controlProps) => (
                <>
                  {control(field, controlProps.id, controlProps)}
                  {editor !== 'sdrDevices' &&
                    editor !== 'pipelineInstances' &&
                    editor !== 'remoteSources' &&
                    editor !== 'unavailable' && (
                    <ResetButton
                      field={field}
                      onReset={() => {
                        setDraft(field.key, toDraft(field, field.default));
                      }}
                    />
                  )}
                </>
              )}
            </Field>
          );
        })}
      </FormGrid>
      {/* Nothing to save when the mode hides every option of the section (General in the Simple mode). */}
      {fields.some(
        (field) =>
          !keptHidden(field) &&
          editorOf(field) !== 'playbackFiles' &&
          editorOf(field) !== 'pipelineInstances' &&
          (shown === undefined || shown(field.key) || errors[field.key] !== undefined),
      ) && (
        <FormActions>
          <p className="form-state" role="status">
            {unsaved > 0 ? t('collection.unsaved', { count: unsaved }) : t('collection.noUnsaved')}
          </p>
          <Button type="submit" form={`config-form-${section}`} variant="primary" disabled={saving}>
            {t('configuration.save')}
          </Button>
        </FormActions>
      )}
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
