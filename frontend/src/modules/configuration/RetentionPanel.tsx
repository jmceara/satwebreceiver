// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { api as applicationApi } from '../../api';
import { isApiClientError } from '../../api/errors';
import {
  CRITERION_KEYS,
  RETENTION_ACTIONS,
  RETENTION_AREAS,
  criterionOf,
  retentionApi,
  type CriterionKey,
  type RetentionAction,
  type RetentionApi,
  type RetentionArea,
  type RetentionPolicy,
  type RetentionPreview,
} from '../../api/retention';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { StateBadge } from '../../components/StateBadge';
import { formatBytes } from '../../components/bytes';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { issueMessage } from './issueMessage';

/** Files the preview dialog lists. */
export const PREVIEW_ROWS = 50;
/** Runs the history table shows. */
export const RUN_ROWS = 20;

const IDENTIFIER = /^[a-z0-9][a-z0-9-]{0,63}$/;

/** One instance for the application: a new one at each render would reload the panel forever. */
const APPLICATION_RETENTION = retentionApi(applicationApi);

interface FormState {
  readonly id: string;
  readonly name: string;
  readonly action: RetentionAction;
  readonly area: RetentionArea;
  readonly satellite: string;
  readonly productType: string;
  readonly rule: string;
  readonly criterion: CriterionKey;
  readonly limit: string;
}

const EMPTY: FormState = {
  id: '',
  name: '',
  action: 'delete',
  area: 'products',
  satellite: '',
  productType: '',
  rule: '',
  criterion: 'maxAgeDays',
  limit: '30',
};

function formOf(policy: RetentionPolicy): FormState {
  const { key, limit } = criterionOf(policy);
  return {
    id: policy.id,
    name: policy.name,
    action: policy.action,
    area: policy.area,
    satellite: policy.satellite ?? '',
    productType: policy.productType ?? '',
    rule: policy.rule ?? '',
    criterion: key,
    limit: String(limit),
  };
}

/** What the preview dialog confirms. */
type Confirming = { readonly kind: 'enable' | 'run'; readonly policy: RetentionPolicy };

/**
 * The retention policies of the Storage section (task 171): the list, the editor, enabling and
 * running a policy only through a dialog that shows its preview, and the history of the runs.
 * Every rule is the server's; it saves a new or changed policy disabled.
 */
export function RetentionPanel({
  api = APPLICATION_RETENTION,
  onChanged,
}: {
  readonly api?: RetentionApi | undefined;
  /** The configuration changed (the document the page holds is out of date). */
  readonly onChanged?: (() => void) | undefined;
}) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const toasts = useToast();
  const loadStatus = useCallback((signal: AbortSignal) => api.getRetention({ signal }), [api]);
  const loadRuns = useCallback((signal: AbortSignal) => api.getRetentionRuns(RUN_ROWS, 0, { signal }), [api]);
  const status = useRequest(loadStatus);
  const runs = useRequest(loadRuns);
  const [editing, setEditing] = useState<{ readonly form: FormState; readonly isNew: boolean } | null>(null);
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
  const changed = () => {
    refresh();
    onChanged?.();
  };
  const fail = (error: unknown) => {
    toasts.notify({
      role: 'error',
      message: isApiClientError(error) ? error.message : t('retention.failed'),
    });
  };
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const time = (value: string) => formatDateTime(new Date(value), 'utc');

  const describeTarget = (policy: RetentionPolicy) =>
    [
      t(`retention.area.${policy.area}`),
      policy.satellite ?? t('retention.anySatellite'),
      policy.productType ?? t('retention.anyType'),
      ...(policy.rule !== undefined ? [t('retention.ofRule', { rule: policy.rule })] : []),
    ].join(' · ');
  const describeCriterion = (policy: RetentionPolicy) => {
    const { key, limit } = criterionOf(policy);
    // A compaction is a matter of age: it acts on what is older, where a deletion keeps what is newer.
    if (policy.action === 'compactLossless') return t('retention.criterionText.compactAge', { limit: formatNumber(limit) });
    return t(`retention.criterionText.${key}`, { limit: formatNumber(limit) });
  };

  const openConfirm = async (kind: Confirming['kind'], policy: RetentionPolicy) => {
    setConfirming({ kind, policy });
    setPreview(null);
    setPreviewError(null);
    try {
      setPreview(await api.previewRetentionPolicy(policy.id, PREVIEW_ROWS));
    } catch (error) {
      setPreviewError(isApiClientError(error) ? error.message : t('retention.failed'));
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
      changed();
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
      changed();
    } catch (error) {
      fail(error);
    } finally {
      setBusy(false);
    }
  };

  const save = async () => {
    if (editing === null) return;
    const { form } = editing;
    const problems: Record<string, string> = {};
    if (!IDENTIFIER.test(form.id)) problems['id'] = t('retention.form.idInvalid');
    if (form.name.trim() === '') problems['name'] = t('retention.form.nameRequired');
    const limit = Number(form.limit.trim());
    if (!/^\d+$/.test(form.limit.trim()) || !Number.isSafeInteger(limit) || limit < 1) {
      problems[form.criterion] = t('retention.form.limitInvalid');
    }
    setFormErrors(problems);
    if (Object.keys(problems).length > 0) return;
    setBusy(true);
    try {
      await api.saveRetentionPolicy(form.id, {
        name: form.name.trim(),
        action: form.action,
        area: form.area,
        satellite: form.satellite.trim() === '' ? null : form.satellite.trim(),
        productType: form.productType.trim() === '' ? null : form.productType.trim(),
        // A rule selects derived versions (task 249): it has no meaning for the received products.
        ...(form.area !== 'products' && form.rule.trim() !== '' && { rule: form.rule.trim() }),
        criterion: form.criterion,
        limit,
      });
      toasts.notify({ role: 'success', message: t('retention.saved') });
      setEditing(null);
      changed();
    } catch (error) {
      if (isApiClientError(error) && error.fields.length > 0) {
        const prefix = `storage.retentionPolicies.${form.id}`;
        const byField: Record<string, string> = {};
        for (const field of error.fields) {
          const option = field.field.startsWith(`${prefix}.`) ? field.field.slice(prefix.length + 1) : 'form';
          byField[option === 'criterion' ? form.criterion : option] ??= issueMessage({ code: field.code }, t, field.message);
        }
        setFormErrors(byField);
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
      changed();
    } catch (error) {
      fail(error);
    }
  };

  const data = status.data;
  const setForm = (change: Partial<FormState>) => {
    setEditing((current) => (current === null ? null : { ...current, form: { ...current.form, ...change } }));
  };
  // A compaction acts on the received products and only by age: the editor offers nothing else.
  const changeAction = (action: RetentionAction) => {
    setForm(action === 'compactLossless' ? { action, area: 'products', criterion: 'maxAgeDays' } : { action });
  };
  const compacting = editing?.form.action === 'compactLossless';

  return (
    <section className="retention" aria-labelledby="retention-title">
      <div className="sdr-editor-head">
        <h3 id="retention-title" className="sdr-heading">
          {t('retention.title')}
        </h3>
        {data !== null &&
          (data.state === 'Error' || data.state === 'Warning' ? (
            <StateBadge state={data.state} reason={data.reason?.message ?? ''} />
          ) : (
            <StateBadge state={data.state} />
          ))}
      </div>
      <p className="field-help">{t('retention.intro')}</p>
      {status.status === 'error' && (
        <Alert tone="error" title={t('retention.unavailable')}>
          {isApiClientError(status.error) ? status.error.message : t('retention.failed')}
        </Alert>
      )}
      {data === null && status.status !== 'error' && <LoadingIndicator />}
      {data !== null && (
        <>
          {data.policies.length === 0 ? (
            <p className="sdr-unavailable">{t('retention.none')}</p>
          ) : (
            <div className="playback-scroll">
              <table className="playback-table">
                <caption className="visually-hidden">{t('retention.caption')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('retention.form.name')}</th>
                    <th scope="col">{t('retention.action')}</th>
                    <th scope="col">{t('retention.target')}</th>
                    <th scope="col">{t('retention.criterion')}</th>
                    <th scope="col">{t('retention.status')}</th>
                    <th scope="col">{t('retention.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {data.policies.map((policy) => (
                    <tr key={policy.id}>
                      <th scope="row">{policy.name}</th>
                      <td>{t(`retention.actionNames.${policy.action}`)}</td>
                      <td>{describeTarget(policy)}</td>
                      <td>{describeCriterion(policy)}</td>
                      <td>
                        <Badge tone={policy.enabled ? 'success' : 'info'}>
                          {policy.enabled ? t('retention.on') : t('retention.off')}
                        </Badge>
                      </td>
                      <td>
                        <div className="sdr-card-actions">
                          <Can permission="storage.manage">
                          <Button
                            aria-label={t('retention.editPolicy', { name: policy.name })}
                            onClick={() => {
                              setFormErrors({});
                              setEditing({ form: formOf(policy), isNew: false });
                            }}
                          >
                            {t('common.edit')}
                          </Button>
                          {policy.enabled ? (
                            <Button
                              disabled={busy}
                              aria-label={t('retention.disablePolicy', { name: policy.name })}
                              onClick={() => void disable(policy)}
                            >
                              {t('retention.disable')}
                            </Button>
                          ) : (
                            <Button
                              disabled={busy}
                              aria-label={t('retention.enablePolicy', { name: policy.name })}
                              onClick={() => void openConfirm('enable', policy)}
                            >
                              {t('retention.enable')}
                            </Button>
                          )}
                          </Can>
                          <Can permission="retention.run">
                          <Button
                            disabled={busy || !policy.enabled || data.runningPolicy !== null}
                            aria-label={t('retention.runPolicy', { name: policy.name })}
                            onClick={() => void openConfirm('run', policy)}
                          >
                            {t('retention.run')}
                          </Button>
                          </Can>
                          <Can permission="storage.manage">
                          <Button
                            variant="danger"
                            aria-label={t('retention.removePolicy', { name: policy.name })}
                            onClick={() => {
                              setRemoving(policy);
                            }}
                          >
                            {t('common.delete')}
                          </Button>
                          </Can>
                        </div>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <div className="structured-actions">
            <Can permission="storage.manage">
              <Button
                onClick={() => {
                  setFormErrors({});
                  setEditing({ form: EMPTY, isNew: true });
                }}
              >
                {t('retention.add')}
              </Button>
            </Can>
            <Button variant="ghost" onClick={refresh}>
              {t('retention.refresh')}
            </Button>
            {data.nextRun !== null && (
              <span className="field-help">{t('retention.nextRun', { time: time(data.nextRun) })}</span>
            )}
          </div>
        </>
      )}

      <h4 className="sdr-heading">{t('retention.history')}</h4>
      {runs.data === null ? (
        runs.status === 'error' ? (
          <p className="sdr-unavailable">{isApiClientError(runs.error) ? runs.error.message : t('retention.failed')}</p>
        ) : (
          <LoadingIndicator />
        )
      ) : runs.data.items.length === 0 ? (
        <p className="sdr-unavailable">{t('retention.noRuns')}</p>
      ) : (
        <div className="playback-scroll">
          <table className="playback-table">
            <caption className="visually-hidden">{t('retention.historyCaption')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('retention.started')}</th>
                <th scope="col">{t('retention.policy')}</th>
                <th scope="col">{t('retention.trigger')}</th>
                <th scope="col">{t('retention.outcome')}</th>
                <th scope="col">{t('retention.files')}</th>
                <th scope="col">{t('retention.released')}</th>
                <th scope="col">{t('retention.skipped')}</th>
                <th scope="col">{t('retention.errors')}</th>
              </tr>
            </thead>
            <tbody>
              {runs.data.items.map((run) => (
                <tr key={run.id}>
                  <th scope="row">{time(run.startedAt)}</th>
                  <td>
                    {run.policyName}{' '}
                    <span className="field-help">
                      {run.action === 'compactLossless' ? `${t('retention.actionNames.compactLossless')} · ` : ''}
                      {run.criterion}
                    </span>
                  </td>
                  <td>{t(`retention.triggers.${run.trigger === 'manual' ? 'manual' : 'scheduled'}`)}</td>
                  <td>
                    {run.outcome === null ? (
                      <StateBadge state="Running" />
                    ) : (
                      <Badge tone={run.outcome === 'completed' ? 'success' : run.outcome === 'error' ? 'error' : 'attention'}>
                        {t(`retention.outcomes.${run.outcome}`)}
                      </Badge>
                    )}
                  </td>
                  <td>{formatNumber(run.filesRemoved)}</td>
                  <td>{bytes(run.bytesReleased)}</td>
                  <td>{formatNumber(run.filesSkipped)}</td>
                  <td>{formatNumber(run.errors)}</td>
                </tr>
              ))}
            </tbody>
          </table>
        </div>
      )}

      <Modal
        open={editing !== null}
        title={editing?.isNew === true ? t('retention.form.newTitle') : t('retention.form.editTitle')}
        closeLabel={t('common.close')}
        onClose={() => {
          setEditing(null);
        }}
        footer={
          <>
            <Button
              onClick={() => {
                setEditing(null);
              }}
            >
              {t('common.cancel')}
            </Button>
            <Button variant="primary" disabled={busy} onClick={() => void save()}>
              {t('common.save')}
            </Button>
          </>
        }
      >
        {editing !== null && (
          <>
            <p className="field-help">{t('retention.form.savedDisabled')}</p>
            {formErrors['form'] !== undefined && <Alert tone="error" title={t('retention.form.notSaved')}>{formErrors['form']}</Alert>}
            <FormGrid>
              <Field label={t('retention.form.id')} help={t('retention.form.idHelp')} error={formErrors['id']} required>
                {(control) => (
                  <Input
                    {...control}
                    type="text"
                    value={editing.form.id}
                    readOnly={!editing.isNew}
                    onChange={(event) => {
                      setForm({ id: event.target.value });
                    }}
                  />
                )}
              </Field>
              <Field label={t('retention.form.name')} error={formErrors['name']} required>
                {(control) => (
                  <Input
                    {...control}
                    type="text"
                    value={editing.form.name}
                    onChange={(event) => {
                      setForm({ name: event.target.value });
                    }}
                  />
                )}
              </Field>
              <Field
                label={t('retention.form.action')}
                help={compacting ? t('retention.form.compactHelp') : t('retention.form.deleteHelp')}
                error={formErrors['action']}
              >
                {(control) => (
                  <Select
                    {...control}
                    value={editing.form.action}
                    onChange={(event) => {
                      changeAction(event.target.value as RetentionAction);
                    }}
                  >
                    {RETENTION_ACTIONS.map((action) => (
                      <option key={action} value={action}>
                        {t(`retention.actionNames.${action}`)}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              <Field label={t('retention.form.area')} error={formErrors['area']}>
                {(control) => (
                  <Select
                    {...control}
                    disabled={compacting}
                    value={editing.form.area}
                    onChange={(event) => {
                      setForm({ area: event.target.value as RetentionArea });
                    }}
                  >
                    {RETENTION_AREAS.map((area) => (
                      <option key={area} value={area}>
                        {t(`retention.area.${area}`)}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              <Field label={t('retention.form.satellite')} help={t('retention.form.satelliteHelp')} error={formErrors['satellite']}>
                {(control) => (
                  <Input
                    {...control}
                    type="text"
                    value={editing.form.satellite}
                    onChange={(event) => {
                      setForm({ satellite: event.target.value });
                    }}
                  />
                )}
              </Field>
              <Field label={t('retention.form.productType')} help={t('retention.form.productTypeHelp')} error={formErrors['productType']}>
                {(control) => (
                  <Input
                    {...control}
                    type="text"
                    value={editing.form.productType}
                    onChange={(event) => {
                      setForm({ productType: event.target.value });
                    }}
                  />
                )}
              </Field>
              {editing.form.area !== 'products' && (
                <Field label={t('retention.form.rule')} help={t('retention.form.ruleHelp')} error={formErrors['rule']}>
                  {(control) => (
                    <Input
                      {...control}
                      type="text"
                      value={editing.form.rule}
                      onChange={(event) => {
                        setForm({ rule: event.target.value });
                      }}
                    />
                  )}
                </Field>
              )}
              <Field label={t('retention.form.criterion')}>
                {(control) => (
                  <Select
                    {...control}
                    disabled={compacting}
                    value={editing.form.criterion}
                    onChange={(event) => {
                      setForm({ criterion: event.target.value as CriterionKey });
                    }}
                  >
                    {CRITERION_KEYS.map((key) => (
                      <option key={key} value={key}>
                        {t(`retention.criteria.${key}`)}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              <Field
                label={t(`retention.limits.${editing.form.criterion}`)}
                error={formErrors[editing.form.criterion]}
                required
              >
                {(control) => (
                  <Input
                    {...control}
                    type="text"
                    inputMode="numeric"
                    value={editing.form.limit}
                    onChange={(event) => {
                      setForm({ limit: event.target.value });
                    }}
                  />
                )}
              </Field>
            </FormGrid>
          </>
        )}
      </Modal>

      <Modal
        open={confirming !== null}
        size="large"
        title={
          confirming?.kind === 'run'
            ? t('retention.preview.runTitle', { name: confirming.policy.name })
            : t('retention.preview.enableTitle', { name: confirming?.policy.name ?? '' })
        }
        closeLabel={t('common.close')}
        onClose={() => {
          setConfirming(null);
        }}
        footer={
          <>
            <Button
              onClick={() => {
                setConfirming(null);
              }}
            >
              {t('common.cancel')}
            </Button>
            <Button
              variant={confirming?.policy.action === 'compactLossless' ? 'primary' : 'danger'}
              disabled={busy || preview === null}
              onClick={() => void confirm()}
            >
              {confirming?.kind !== 'run'
                ? t('retention.preview.confirmEnable')
                : confirming.policy.action === 'compactLossless'
                  ? t('retention.preview.confirmCompact')
                  : t('retention.preview.confirmRun')}
            </Button>
          </>
        }
      >
        {previewError !== null && <Alert tone="error" title={t('retention.preview.failed')}>{previewError}</Alert>}
        {preview === null && previewError === null && <LoadingIndicator />}
        {preview !== null && (
          <>
            {confirming?.policy.action === 'compactLossless' ? (
              <>
                <Alert tone="attention" title={t('retention.preview.compactTitle')}>
                  {t('retention.preview.compactSummary', { count: formatNumber(preview.count), size: bytes(preview.totalBytes) })}
                </Alert>
                <p className="field-help">{t('retention.preview.compactNote')}</p>
                {preview.count > 0 &&
                  (preview.estimate === null ? (
                    <p className="field-help">{t('retention.preview.noEstimate')}</p>
                  ) : (
                    <p>
                      {t('retention.preview.estimate', {
                        saving: bytes(preview.estimate.savingBytes),
                        samples: formatNumber(preview.estimate.samples),
                      })}
                    </p>
                  ))}
              </>
            ) : (
              <Alert tone="attention" title={t('retention.preview.irreversible')}>
                {t('retention.preview.summary', { count: formatNumber(preview.count), size: bytes(preview.totalBytes) })}
              </Alert>
            )}
            {confirming?.kind === 'enable' && (
              <p className="field-help">
                {confirming.policy.action === 'compactLossless' ? t('retention.preview.enableNoteCompact') : t('retention.preview.enableNote')}
              </p>
            )}
            {preview.items.length > 0 && (
              <div className="playback-scroll">
                <table className="playback-table">
                  <caption className="visually-hidden">{t('retention.preview.caption')}</caption>
                  <thead>
                    <tr>
                      <th scope="col">{t('retention.preview.file')}</th>
                      <th scope="col">{t('retention.preview.productTime')}</th>
                      <th scope="col">{t('retention.preview.size')}</th>
                      <th scope="col">{t('retention.preview.onDisk')}</th>
                    </tr>
                  </thead>
                  <tbody>
                    {preview.items.map((item) => (
                      <tr key={item.id}>
                        <th scope="row" className="playback-path">
                          {item.area}/{item.path}
                          {item.dependants > 0 && (
                            <span className="field-help"> {t('retention.preview.dependants', { count: formatNumber(item.dependants) })}</span>
                          )}
                        </th>
                        <td>{time(item.productTime)}</td>
                        <td>{bytes(item.sizeBytes)}</td>
                        <td>{item.sizeOnDiskBytes === null ? t('retention.preview.missing') : bytes(item.sizeOnDiskBytes)}</td>
                      </tr>
                    ))}
                  </tbody>
                </table>
              </div>
            )}
            {preview.count > preview.items.length && (
              <p className="field-help">
                {t('retention.preview.more', { shown: formatNumber(preview.items.length), count: formatNumber(preview.count) })}
              </p>
            )}
          </>
        )}
      </Modal>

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
    </section>
  );
}
