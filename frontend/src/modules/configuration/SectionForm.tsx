// SPDX-License-Identifier: GPL-3.0-or-later

import { useRef, useState, type SubmitEvent } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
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
import { PipelineInstancesEditor, type InstanceApi } from './PipelineInstancesEditor';
import type { InstanceRow } from './pipelineInstances';
import { PlaybackFilesEditor } from './PlaybackFilesEditor';
import { playbackMetadata, type PlaybackRow } from './playbackFiles';
import { CANCELLED, SAVED, refused, type ItemSaveResult, type SaveItem } from './itemSave';
import { ReceiversEditor } from './ReceiversEditor';
import { rowsFromJson as remotesFromJson } from './remoteSources';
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
  /** The channels the SDR device list follows (`sdr.devices`). */
  readonly socket: Pick<SocketClient, 'subscribe'>;
  readonly onSaved: (saved: ConfigSaved, values: Record<string, unknown>) => void;
  /** The server refused the save because the document changed meanwhile. */
  readonly onConflict: () => void;
  /** Open the form of a new pipeline instance on arrival ("New reception"). */
  readonly newReception?: boolean | undefined;
  /**
   * Whether an option is shown (the interface mode, ADR-026); all are by default. A hidden option
   * keeps its stored value and is saved with the section, and it is shown again whenever it has a
   * problem, so the Simple mode never hides an error.
   */
  readonly shown?: ((key: string) => boolean) | undefined;
}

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
} as const satisfies Record<ParseReason, TranslationKey>;

/** The problems of one field: of the whole field and of its rows (lists and maps). */
interface FieldErrors {
  readonly field?: string | undefined;
  readonly rows: Readonly<Record<number, string>>;
  /** Problems inside an entry the field edits whole (SDR devices), by their path in the field. */
  readonly details?: Readonly<Record<string, string>> | undefined;
}

const NO_ROWS: Readonly<Record<number, string>> = {};

/** The raw playback files the document declares (`sdr.playbackFiles`): the sources a file instance can name. */
function playbackFilesOf(settings: Record<string, unknown>): Record<string, unknown> {
  const sdr = settings['sdr'];
  const files = typeof sdr === 'object' && sdr !== null ? (sdr as Record<string, unknown>)['playbackFiles'] : undefined;
  return typeof files === 'object' && files !== null && !Array.isArray(files) ? (files as Record<string, unknown>) : {};
}
const NO_DETAILS: Readonly<Record<string, string>> = {};

/** `pipelines.instances` of the document: the receptions that use each receiver (task 296). */
function pipelineInstancesOf(settings: Record<string, unknown>): unknown {
  const pipelines = settings['pipelines'];
  return typeof pipelines === 'object' && pipelines !== null ? (pipelines as Record<string, unknown>)['instances'] : undefined;
}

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
  socket,
  onSaved,
  onConflict,
  newReception,
  shown,
}: SectionFormProps) {
  const { t, setLanguage } = useI18n();
  const toasts = useToast();
  const [drafts, setDrafts] = useState<Record<string, Draft>>(() =>
    Object.fromEntries(fields.map((field) => [field.key, toDraft(field, valueAt(settings, field))])),
  );
  const [errors, setErrors] = useState<Record<string, FieldErrors>>({});
  const choices = useChoiceData(api, fields);
  const playbackNames = Object.keys(playbackFilesOf(settings));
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
    return Object.keys(problems).length === 0 ? values : null;
  };

  const changed = (values: Record<string, unknown>) =>
    fields.filter((field) => !sameValue(values[optionOf(field)], valueAt(settings, field)));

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
      const entry = (byField[place.field] ??= { rows: {}, details: {} });
      if (place.row === null) entry.field ??= problem.message;
      else entry.rows[place.row] ??= problem.message;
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

  /** The problems of the server as the details of the options a dialog edits, and the rest as one message. */
  const itemProblems = (list: readonly { path: string; message: string }[]): ItemSaveResult => {
    const details: Record<string, Record<string, string>> = {};
    const other: string[] = [];
    for (const problem of list) {
      const detail = locateDetail(problem.path, fields);
      if (detail === null) {
        other.push(problem.message);
        continue;
      }
      const option = (details[detail.field] ??= {});
      option[detail.sub] ??= problem.message;
    }
    return { ok: false, cancelled: false, details, message: other.length > 0 ? other.join(' ') : null };
  };

  // The confirmation of an item save that affects the reception: the promise the dialog waits on.
  const itemConfirm = useRef<((go: boolean) => void) | null>(null);
  const [confirmingItem, setConfirmingItem] = useState(false);
  const answerItem = (go: boolean) => {
    setConfirmingItem(false);
    const resolve = itemConfirm.current;
    itemConfirm.current = null;
    resolve?.(go);
  };

  /**
   * Saves the section from a dialog (ADR-035): the options as stored, with `changes` replacing some of
   * them, so an unsaved edit of the page form is not sent. Validated first; a change that affects the
   * reception is confirmed; the problems come back to the dialog.
   */
  const saveItem: SaveItem = async (changes) => {
    const values: Record<string, unknown> = Object.fromEntries(fields.map((field) => [optionOf(field), valueAt(settings, field)]));
    Object.assign(values, changes);
    try {
      const report = await api.validateConfigSection(section, values);
      const blocking = report.issues.filter((issue) => issue.severity === 'error');
      if (blocking.length > 0) {
        return itemProblems(blocking.map((issue) => ({ path: issue.path, message: issueMessage(issue, t) })));
      }
    } catch (error) {
      return refused(isApiClientError(error) ? error.message : t('configuration.saveFailed'));
    }
    const affects = fields.some(
      (field) =>
        field.affectsReception &&
        Object.hasOwn(changes, optionOf(field)) &&
        !sameValue(changes[optionOf(field)], valueAt(settings, field)),
    );
    if (affects) {
      const go = await new Promise<boolean>((resolve) => {
        itemConfirm.current = resolve;
        setConfirmingItem(true);
      });
      if (!go) return CANCELLED;
    }
    try {
      const saved = await api.saveConfigSection(section, values, revision);
      toasts.notify({ role: 'success', message: t('configuration.saved') });
      onSaved(saved, values);
      return SAVED;
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        onConflict();
        return refused(t('configuration.conflictTitle'));
      }
      if (isApiClientError(error) && error.fields.length > 0) {
        return itemProblems(
          error.fields.map((field) => ({ path: field.field, message: issueMessage({ code: field.code }, t, field.message) })),
        );
      }
      return refused(isApiClientError(error) ? error.message : t('configuration.saveFailed'));
    }
  };

  // The receivers of the SDR section are one list (task 295): the device entries and the remote
  // sources are edited together, where the first of the two the mode shows would be.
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
        return (
          <ReceiversEditor
            entries={devicesField === undefined ? {} : (valueAt(settings, devicesField) as EntriesJson | undefined) ?? {}}
            remotes={remoteField === undefined ? [] : remotesFromJson(valueAt(settings, remoteField))}
            showLocal={devicesField !== undefined && visible(devicesField)}
            devicesOption={devicesField === undefined ? null : optionOf(devicesField)}
            remoteOption={remoteField === undefined ? null : optionOf(remoteField)}
            remoteMax={remoteField?.maxItems ?? null}
            services={{ api, socket }}
            saveItem={saveItem}
            instances={pipelineInstancesOf(settings)}
          />
        );
      case 'playbackFiles': {
        const metadata = playbackMetadata(field);
        return metadata === null ? null : (
          <PlaybackFilesEditor
            rows={Array.isArray(draft) ? (draft as readonly PlaybackRow[]) : []}
            metadata={metadata}
            rowErrors={rowErrors}
            problems={errors[field.key]?.details ?? NO_DETAILS}
            option={optionOf(field)}
            saveItem={saveItem}
          />
        );
      }
      case 'pipelineInstances':
        return (
          <PipelineInstancesEditor
            rows={Array.isArray(draft) ? (draft as readonly InstanceRow[]) : []}
            option={optionOf(field)}
            saveItem={saveItem}
            maxItems={field.maxItems}
            nameMaxLength={field.maxLength}
            rowErrors={rowErrors}
            problems={errors[field.key]?.details ?? NO_DETAILS}
            playbackNames={playbackNames}
            api={api}
            socket={socket}
            startNew={newReception}
          />
        );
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
      case 'publicGallery':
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
    <form id={`config-form-${section}`} onSubmit={(event) => void submit(event)} noValidate>
      {formError !== null && (
        <Alert tone="error" title={t('configuration.notSaved')}>
          {formError}
        </Alert>
      )}
      <FormGrid>
        {fields.map((field) => {
          // The retention policies are edited by their panel; the form keeps them as they are.
          if (keptHidden(field)) return null;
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
              />
            );
          }
          if (editorOf(field) === 'sdrDevices' || editorOf(field) === 'remoteSources') {
            if (field.key !== receiversAt) return null;
            return (
              <div key="receivers" className="field field-full">
                {control(field, `config-${field.key}`, { id: `config-${field.key}`, 'aria-describedby': undefined, 'aria-invalid': undefined, required: undefined })}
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
          !keptHidden(field) && (shown === undefined || shown(field.key) || errors[field.key] !== undefined),
      ) && (
        <FormActions>
          <Button type="submit" form={`config-form-${section}`} variant="primary" disabled={saving}>
            {t('configuration.save')}
          </Button>
        </FormActions>
      )}
      <ConfirmDialog
        open={confirmingItem}
        tone="neutral"
        title={t('configuration.confirmReceptionTitle')}
        message={t('configuration.confirmReceptionText')}
        confirmLabel={t('configuration.confirmSave')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          answerItem(false);
        }}
        onConfirm={() => {
          answerItem(true);
        }}
      />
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
