// SPDX-License-Identifier: GPL-3.0-or-later

import { RefreshCw } from 'lucide-react';
import { useCallback, useState } from 'react';
import { useNavigate } from 'react-router';

import { isApiClientError } from '../../api/errors';
import { actsByAgeOnly, criterionOf, type RetentionApi, type RetentionPolicy, type RetentionPreview, type RetentionRun } from '../../api/retention';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Icon } from '../../components/Icon';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { StateBadge } from '../../components/StateBadge';
import { formatBytes } from '../../components/bytes';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import {
  CollectionScreen,
  collectionPath,
  type CollectionItem,
  type ItemAction,
  type ItemEvent,
  type ItemSection,
  type ItemState,
  type ScreenDescription,
} from '../../shared/collection';
import { APPLICATION_RETENTION } from '../configuration/applicationRetention';
import { issueMessage } from '../configuration/issueMessage';
import { refused, SAVED, type ItemSaveResult } from '../configuration/itemSave';
import {
  draftOf,
  emptyForm,
  formOf,
  policySentence,
  scheduleOfMinutes,
  sentenceInputOf,
  typeLabel,
  type PolicyForm,
} from '../configuration/retentionModel';
import { useRetentionChoices } from '../configuration/useRetentionChoices';
import { formWithChanges, policySettingsGroups, POLICY_OPTIONS } from './policySettings';
import { NewPolicyDialog, PreviewDialog, type Confirming } from './RetentionDialogs';

/** The module of the screen (`/retention-policies/<policy>/<section>`). */
export const RETENTION_MODULE = 'retention-policies';
/** Files the preview dialog lists. */
export const PREVIEW_ROWS = 50;
/** The latest runs of the station read for the *Runs* section of each policy. */
export const RUN_ROWS = 100;

/** Where a problem of a policy (`storage.retentionPolicies.<id>.<path>`) is shown: the option of its field, or the section. */
function optionOfProblem(path: string, form: PolicyForm): string | null {
  const first = path.split('.')[0] ?? '';
  // `criterion` names the number of the criterion; `maxAge.unit` and `schedule.every` belong to their number.
  const option = first === 'criterion' ? form.criterion : first;
  return (POLICY_OPTIONS as readonly string[]).includes(option) ? option : null;
}

/**
 * The retention policies (task 171) as a collection screen (task 339, ADR-038): each policy is an
 * item with *Overview*, *Settings* and *Runs*. A policy is enabled, or run, only through the dialog
 * that shows the files it would act on now, with the digest of that preview; a policy saved here is
 * saved disabled, as the server rules. *New policy* keeps the editor dialog of task 257; *Remove*
 * asks first and deletes no file. The changes need `storage.manage` and running needs
 * `retention.run`; the server decides.
 */
export function RetentionPoliciesPage({ api = APPLICATION_RETENTION }: { readonly api?: RetentionApi | undefined }) {
  const i18n = useI18n();
  const { t, language, formatNumber, formatDateTime } = i18n;
  const toasts = useToast();
  const navigate = useNavigate();
  const mayManage = useCan('storage.manage');
  const mayRun = useCan('retention.run');
  const loadStatus = useCallback((signal: AbortSignal) => api.getRetention({ signal }), [api]);
  const loadRuns = useCallback((signal: AbortSignal) => api.getRetentionRuns(RUN_ROWS, 0, { signal }), [api]);
  const status = useRequest(loadStatus);
  const runs = useRequest(loadRuns);
  const choices = useRetentionChoices(api);
  const [creating, setCreating] = useState<PolicyForm | null>(null);
  const [formErrors, setFormErrors] = useState<Record<string, string>>({});
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [preview, setPreview] = useState<RetentionPreview | null>(null);
  const [previewError, setPreviewError] = useState<string | null>(null);
  const [removing, setRemoving] = useState<RetentionPolicy | null>(null);
  const [busy, setBusy] = useState(false);

  const refresh = () => {
    status.reload();
    runs.reload();
  };
  const failure = (error: unknown) => (isApiClientError(error) ? error.message : t('retention.failed'));
  const fail = (error: unknown) => {
    toasts.notify({ role: 'error', message: failure(error) });
  };
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const time = (value: string) => formatDateTime(new Date(value), 'utc');
  const data = status.data;
  const defaultMinutes = data?.intervalMinutes ?? 60;

  const satelliteName = (id: string) => choices.satellites.find((item) => item.id === id)?.name ?? id;
  const describeTarget = (policy: RetentionPolicy) =>
    [
      t(`retention.area.${policy.area}`),
      policy.satellites.length === 0 ? t('retention.anySatellite') : policy.satellites.map(satelliteName).join(', '),
      policy.productTypes.length === 0 ? t('retention.anyType') : policy.productTypes.map((type) => typeLabel(t, type)).join(', '),
      ...(policy.statuses.length > 0 ? [policy.statuses.map((name) => t(`retention.statusNames.${name}`)).join(', ')] : []),
      ...(policy.rule !== undefined ? [t('retention.ofRule', { rule: policy.rule })] : []),
    ].join(' · ');
  const describeCriterion = (policy: RetentionPolicy) => {
    const { key, limit, unit } = criterionOf(policy);
    // A compaction is a matter of age: it acts on what is older, where a deletion keeps what is newer.
    if (actsByAgeOnly(policy.action)) {
      return t('retention.criterionText.compactAge', { count: limit, unit: t(`retention.units.${unit ?? 'days'}`, { count: limit }) });
    }
    if (key === 'maxAge') {
      return t('retention.criterionText.maxAge', { count: limit, unit: t(`retention.units.${unit ?? 'days'}`, { count: limit }) });
    }
    if (key === 'maxTotalMib') return t('retention.criterionText.maxTotalMib', { limit: bytes(limit * 1_048_576) });
    return t('retention.criterionText.maxFiles', { count: limit });
  };
  const describeSchedule = (policy: RetentionPolicy) => {
    const schedule = policy.schedule ?? scheduleOfMinutes(defaultMinutes);
    return t('retention.checkedEvery', { count: schedule.every, unit: t(`retention.units.${schedule.unit}`, { count: schedule.every }) });
  };

  const openConfirm = async (kind: Confirming['kind'], policy: RetentionPolicy) => {
    setConfirming({ kind, policy });
    setPreview(null);
    setPreviewError(null);
    try {
      setPreview(await api.previewRetentionPolicy(policy.id, PREVIEW_ROWS));
    } catch (error) {
      setPreviewError(failure(error));
    }
  };

  const confirm = async () => {
    if (confirming === null || preview === null) return;
    setBusy(true);
    try {
      if (confirming.kind === 'enable') {
        await api.enableRetentionPolicy(confirming.policy.id, preview.digest);
        toasts.notify({ role: 'success', message: t('retention.enabled') });
      } else {
        await api.runRetentionPolicy(confirming.policy.id, preview.digest);
        toasts.notify({ role: 'success', message: t('retention.runRequested') });
      }
      setConfirming(null);
      refresh();
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
    }
  };

  const disable = async (policy: RetentionPolicy) => {
    setBusy(true);
    try {
      await api.disableRetentionPolicy(policy.id);
      toasts.notify({ role: 'success', message: t('retention.disabled') });
      refresh();
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
    }
  };

  /** The problems of the server by option of the form, and what belongs to no field. */
  const serverProblems = (error: unknown, form: PolicyForm): { byOption: Record<string, string>; rest: string | null } => {
    const byOption: Record<string, string> = {};
    let rest: string | null = null;
    if (isApiClientError(error) && error.fields.length > 0) {
      const prefix = `storage.retentionPolicies.${form.id}.`;
      for (const field of error.fields) {
        const message = issueMessage({ code: field.code }, t, field.message);
        const option = field.field.startsWith(prefix) ? optionOfProblem(field.field.slice(prefix.length), form) : null;
        if (option === null) rest ??= message;
        else byOption[option] ??= message;
      }
      return { byOption, rest };
    }
    return { byOption, rest: failure(error) };
  };

  /** The save of the Settings section: the policy alone, saved disabled. */
  const saveSettings = async (policy: RetentionPolicy, changes: Readonly<Record<string, unknown>>): Promise<ItemSaveResult> => {
    const form = formWithChanges(formOf(policy, defaultMinutes), changes);
    const { draft, problems } = draftOf(form, false);
    if (draft === null) {
      const details = Object.fromEntries(Object.entries(problems).map(([option, problem]) => [option, { '': t(`retention.form.${problem}`) }]));
      return { ok: false, cancelled: false, details, message: null };
    }
    setBusy(true);
    try {
      await api.saveRetentionPolicy(policy.id, draft);
      toasts.notify({ role: 'success', message: t('retention.saved') });
      return SAVED;
    } catch (error) {
      const { byOption, rest } = serverProblems(error, form);
      if (Object.keys(byOption).length === 0) return refused(rest ?? t('retention.failed'));
      return { ok: false, cancelled: false, details: Object.fromEntries(Object.entries(byOption).map(([option, text]) => [option, { '': text }])), message: rest };
    } finally {
      setBusy(false);
      refresh();
    }
  };

  const create = async () => {
    if (creating === null) return;
    const form = creating;
    const { draft, problems } = draftOf(form, true);
    if (draft === null) {
      setFormErrors(Object.fromEntries(Object.entries(problems).map(([field, problem]) => [field, t(`retention.form.${problem}`)])));
      return;
    }
    setFormErrors({});
    setBusy(true);
    try {
      await api.saveRetentionPolicy(form.id, draft);
      toasts.notify({ role: 'success', message: t('retention.saved') });
      setCreating(null);
      refresh();
      void navigate(collectionPath(RETENTION_MODULE, form.id));
    } catch (error) {
      if (isApiClientError(error) && error.fields.length > 0) {
        const { byOption, rest } = serverProblems(error, form);
        setFormErrors({ ...byOption, ...(rest !== null && { form: rest }) });
      } else {
        fail(error);
      }
    } finally {
      setBusy(false);
    }
  };

  const remove = async () => {
    if (removing === null) return;
    const policy = removing;
    setRemoving(null);
    try {
      await api.removeRetentionPolicy(policy.id);
      toasts.notify({ role: 'success', message: t('retention.removed') });
      refresh();
      void navigate(collectionPath(RETENTION_MODULE));
    } catch (error) {
      fail(error);
    }
  };

  const title = t('modules.retentionPolicies');
  const purpose = t('retentionPolicies.purpose');
  if (data === null) {
    return (
      <>
        <PageHeader title={title} subtitle={purpose} />
        {status.status === 'error' ? (
          <Alert tone="error" title={t('retention.unavailable')}>
            {failure(status.error)}
          </Alert>
        ) : (
          <LoadingIndicator />
        )}
      </>
    );
  }

  /** The policy whose run is in progress: no other run can start meanwhile. */
  const runningPolicy = data.runningPolicy;
  const runsOf = (policy: RetentionPolicy): readonly RetentionRun[] | null =>
    runs.data === null ? null : runs.data.items.filter((run) => run.policyId === policy.id);
  const outcomeWord = (run: RetentionRun) => (run.outcome === null ? t('retentionPolicies.runInProgress') : t(`retention.outcomes.${run.outcome}`));
  const runState = (run: RetentionRun): ItemState => {
    switch (run.outcome) {
      case null:
        return { name: 'Running' };
      case 'completed':
        return { name: 'Available' };
      case 'stopped':
        return { name: 'Stopped' };
      case 'interrupted':
        return { name: 'Warning', reason: t('retention.outcomes.interrupted') };
      case 'error':
        return { name: 'Error', reason: run.outcomeDetail ?? t('retention.outcomes.error') };
    }
  };
  const lastRun = (policy: RetentionPolicy) => {
    const own = runsOf(policy);
    if (own === null) return '';
    const latest = own[0];
    return latest === undefined ? t('retentionPolicies.neverRun') : t('retentionPolicies.lastRunText', { time: time(latest.startedAt), outcome: outcomeWord(latest) });
  };
  const stateOf = (policy: RetentionPolicy): ItemState => {
    if (!policy.enabled) return { name: 'Stopped', reason: t('retention.off') };
    return runningPolicy === policy.id ? { name: 'Running' } : { name: 'Available' };
  };

  function actionsOf(policy: RetentionPolicy): ItemAction[] {
    const actions: ItemAction[] = [];
    if (mayManage) {
      actions.push(
        policy.enabled
          ? {
              id: 'disable',
              label: t('retention.disable'),
              disabled: busy,
              onAct: () => {
                void disable(policy);
              },
            }
          : {
              id: 'enable',
              label: t('retention.enable'),
              disabled: busy,
              onAct: () => {
                void openConfirm('enable', policy);
              },
            },
      );
    }
    if (mayRun) {
      actions.push({
        id: 'run',
        label: t('retention.run'),
        quick: true,
        disabled: busy || !policy.enabled || runningPolicy !== null,
        onAct: () => {
          void openConfirm('run', policy);
        },
      });
    }
    if (mayManage) {
      actions.push({
        id: 'remove',
        label: t('retentionPolicies.remove'),
        danger: true,
        disabled: busy,
        onAct: () => {
          setRemoving(policy);
        },
      });
    }
    return actions;
  }

  function runEvent(run: RetentionRun): ItemEvent {
    return {
      id: run.id,
      time: run.startedAt,
      state: runState(run),
      text: [
        t('retentionPolicies.runText', {
          outcome: outcomeWord(run),
          trigger: t(`retention.triggers.${run.trigger === 'manual' ? 'manual' : 'scheduled'}`),
          criterion:
            run.action === 'compactLossless' || run.action === 'reduce'
              ? `${t(`retention.actionNames.${run.action}`)} · ${run.criterion}`
              : run.criterion,
          files: formatNumber(run.filesRemoved),
          released: bytes(run.bytesReleased),
          skipped: formatNumber(run.filesSkipped),
          errors: formatNumber(run.errors),
        }),
        ...(run.outcomeDetail !== null && run.outcome !== 'error' ? [run.outcomeDetail] : []),
      ].join(' '),
    };
  }

  function sectionsOf(policy: RetentionPolicy): ItemSection[] {
    const form = formOf(policy, defaultMinutes);
    const own = runsOf(policy);
    const latest = own?.[0];
    const overview: ItemSection = {
      id: 'overview',
      label: t('retentionPolicies.section.overview'),
      blocks: [
        { kind: 'text', text: policySentence(t, language, sentenceInputOf(form), satelliteName) },
        {
          kind: 'facts',
          rows: [
            { id: 'id', label: t('retention.form.id'), value: policy.id, mono: true },
            { id: 'state', label: t('retention.status'), value: policy.enabled ? t('retention.on') : t('retention.off') },
            { id: 'action', label: t('retention.action'), value: t(`retention.actionNames.${policy.action}`) },
            { id: 'target', label: t('retention.target'), value: describeTarget(policy) },
            { id: 'criterion', label: t('retention.criterion'), value: describeCriterion(policy) },
            { id: 'schedule', label: t('retentionPolicies.schedule'), value: describeSchedule(policy) },
            {
              id: 'lastRun',
              label: t('retentionPolicies.lastRun'),
              value: own === null ? t('retentionPolicies.runsUnknown') : lastRun(policy),
              note: latest === undefined ? undefined : runEvent(latest).text,
            },
          ],
        },
      ],
    };
    const settings: ItemSection = {
      id: 'settings',
      label: t('retentionPolicies.section.settings'),
      blocks: [
        { kind: 'text', text: t('retention.form.savedDisabled') },
        ...(choices.failed ? [{ kind: 'text' as const, text: `${t('retention.form.choicesFailed')}: ${t('retention.form.choicesFailedText')}` }] : []),
        mayManage
          ? {
              kind: 'settings' as const,
              groups: policySettingsGroups(t, form, choices),
              save: (changes) => saveSettings(policy, changes),
            }
          : { kind: 'text' as const, text: t('retentionPolicies.viewOnly') },
      ],
    };
    const runSection: ItemSection = {
      id: 'runs',
      label: t('retentionPolicies.section.runs'),
      blocks:
        own === null
          ? [
              {
                kind: 'live',
                content: runs.status === 'error' ? <p className="sdr-unavailable">{failure(runs.error)}</p> : <LoadingIndicator />,
              },
            ]
          : [
              { kind: 'text', text: t('retentionPolicies.runsNote', { count: RUN_ROWS }) },
              { kind: 'events', events: own.map(runEvent), empty: t('retentionPolicies.noRuns') },
            ],
    };
    return [overview, settings, runSection];
  }

  function itemOf(policy: RetentionPolicy): CollectionItem {
    return {
      id: policy.id,
      name: policy.name,
      description: describeTarget(policy),
      state: stateOf(policy),
      tag: t(`retention.actionNames.${policy.action}`),
      summary: {
        criterion: describeCriterion(policy),
        schedule: describeSchedule(policy),
        lastRun: lastRun(policy),
      },
      actions: actionsOf(policy),
      sections: sectionsOf(policy),
    };
  }

  const toolbar = (
    <div className="retention-toolbar">
      <p className="field-help">{t('retention.intro')}</p>
      <div className="structured-actions">
        {data.state === 'Error' || data.state === 'Warning' ? (
          <StateBadge state={data.state} reason={data.reason?.message ?? ''} />
        ) : (
          <StateBadge state={data.state} />
        )}
        <Button variant="ghost" onClick={refresh}>
          <Icon icon={RefreshCw} />
          {t('retention.refresh')}
        </Button>
        {data.nextRun !== null && <span className="field-help">{t('retention.nextRun', { time: time(data.nextRun) })}</span>}
      </div>
    </div>
  );

  const description: ScreenDescription = {
    module: RETENTION_MODULE,
    title,
    purpose,
    noun: { one: t('retentionPolicies.noun.one'), many: t('retentionPolicies.noun.many') },
    add: mayManage
      ? {
          label: t('retention.add'),
          onAdd: () => {
            setFormErrors({});
            setCreating(emptyForm(defaultMinutes));
          },
        }
      : undefined,
    summaryColumns: [
      { id: 'criterion', label: t('retention.criterion') },
      { id: 'schedule', label: t('retentionPolicies.schedule') },
      { id: 'lastRun', label: t('retentionPolicies.lastRun') },
    ],
    items: data.policies.map(itemOf),
    empty: { title: t('retentionPolicies.emptyTitle'), text: t('retention.none') },
    toolbar,
  };

  return (
    <>
      <CollectionScreen description={description} />
      <NewPolicyDialog
        form={creating}
        errors={formErrors}
        busy={busy}
        choices={choices}
        onChange={(change) => {
          setCreating((current) => (current === null ? null : { ...current, ...change }));
        }}
        onCancel={() => {
          setCreating(null);
        }}
        onSave={() => void create()}
      />
      <PreviewDialog
        key={confirming === null ? 'closed' : `${confirming.kind}:${confirming.policy.id}`}
        confirming={confirming}
        preview={preview}
        error={previewError}
        busy={busy}
        onCancel={() => {
          setConfirming(null);
        }}
        onConfirm={() => void confirm()}
      />
      <ConfirmDialog
        open={removing !== null}
        title={t('retention.removeTitle')}
        message={t('retention.removeText', { name: removing?.name ?? '' })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => void remove()}
      />
    </>
  );
}
