// SPDX-License-Identifier: GPL-3.0-or-later

import { Pencil, Plus, Trash2 } from 'lucide-react';
import { useCallback, useEffect, useId, useState } from 'react';

import { api } from '../../api';
import {
  ALERT_CONDITIONS,
  ALERT_SETTINGS_CHANGED_EVENT,
  ALERT_SEVERITIES,
  ALERT_SOURCES,
  type AlertNoise,
  type AlertRule,
  type AlertRuleServices,
  type AlertRules,
} from '../../api/alerts';
import { isApiClientError } from '../../api/errors';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { issueMessage } from '../configuration/issueMessage';
import { severityTone, sourceKey } from './alertsModel';
import {
  ALERT_DAYS,
  hasDuration,
  hasThreshold,
  isImplemented,
  MAX_QUIET_PERIODS,
  newDraft,
  draftOf,
  noiseBody,
  noiseDraftOf,
  noiseOfDraft,
  ruleBody,
  rulesBody,
  specOf,
  withSource,
  type NoiseDraft,
  type RuleDraft,
} from './rulesModel';

const APPLICATION_SERVICES: AlertRuleServices = { api };

/** The outcome of a save: `null` when it went through, or what to show. */
type SaveOutcome = { readonly messages: readonly string[]; readonly conflict: boolean } | null;

function SourceLabel({ source }: { readonly source: string }) {
  const { t } = useI18n();
  const key = sourceKey(source);
  return <>{key === null ? source : t(key)}</>;
}

function RuleForm({
  draft,
  creating,
  problems,
  busy,
  onChange,
  onSave,
  onClose,
}: {
  readonly draft: RuleDraft;
  readonly creating: boolean;
  readonly problems: readonly string[];
  readonly busy: boolean;
  readonly onChange: (draft: RuleDraft) => void;
  readonly onSave: () => void;
  readonly onClose: () => void;
}) {
  const { t } = useI18n();
  const spec = specOf(draft.source);
  const conditions = spec?.conditions ?? ALERT_CONDITIONS;
  const unit = spec?.unit ?? null;
  return (
    <Modal
      open
      title={creating ? t('alerts.rules.newTitle') : t('alerts.rules.editTitle', { id: draft.id })}
      closeLabel={t('common.close')}
      onClose={onClose}
      footer={
        <>
          <Button variant="secondary" onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button disabled={busy} onClick={onSave}>
            {t('common.save')}
          </Button>
        </>
      }
    >
      {problems.length > 0 && (
        <Alert tone="error" title={t('alerts.rules.refusedTitle')}>
          <ul>
            {problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Alert>
      )}
      <FormGrid>
        <Field label={t('alerts.rules.id')} help={creating ? t('alerts.rules.idHelp') : undefined} required>
          {(control) => (
            <Input
              {...control}
              value={draft.id}
              readOnly={!creating}
              onChange={(event) => {
                onChange({ ...draft, id: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.col.source')} required>
          {(control) => (
            <Select
              {...control}
              value={draft.source}
              onChange={(event) => {
                onChange(withSource(draft, event.target.value));
              }}
            >
              {ALERT_SOURCES.map((source) => {
                const available = isImplemented(source) || source === draft.source;
                return (
                  <option key={source} value={source} disabled={!available}>
                    {isImplemented(source)
                      ? t(sourceKey(source) ?? 'alerts.none')
                      : `${t(sourceKey(source) ?? 'alerts.none')} (${t('states.notImplemented')})`}
                  </option>
                );
              })}
            </Select>
          )}
        </Field>
        <Field label={t('alerts.rules.condition')} required>
          {(control) => (
            <Select
              {...control}
              value={draft.condition}
              onChange={(event) => {
                const condition = ALERT_CONDITIONS.find((value) => value === event.target.value) ?? draft.condition;
                onChange({ ...draft, condition, threshold: hasThreshold(condition) ? draft.threshold : '' });
              }}
            >
              {ALERT_CONDITIONS.filter((condition) => conditions.includes(condition)).map((condition) => (
                <option key={condition} value={condition}>
                  {t(`alerts.rules.conditions.${condition}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        {hasThreshold(draft.condition) && (
          <Field
            label={unit === null ? t('alerts.detail.threshold') : t('alerts.rules.thresholdUnit', { unit })}
            help={spec === null || unit === null ? undefined : t('alerts.rules.range', { minimum: spec.minimum, maximum: spec.maximum })}
            required
          >
            {(control) => (
              <Input
                {...control}
                type="number"
                step="any"
                value={draft.threshold}
                onChange={(event) => {
                  onChange({ ...draft, threshold: event.target.value });
                }}
              />
            )}
          </Field>
        )}
        {hasDuration(draft.condition) && (
          <Field label={t('alerts.rules.duration')} help={t('alerts.rules.durationHelp')}>
            {(control) => (
              <Input
                {...control}
                type="number"
                step="1"
                value={draft.forSeconds}
                onChange={(event) => {
                  onChange({ ...draft, forSeconds: event.target.value });
                }}
              />
            )}
          </Field>
        )}
        <Field label={t('alerts.col.severity')}>
          {(control) => (
            <Select
              {...control}
              value={draft.severity}
              onChange={(event) => {
                const severity = ALERT_SEVERITIES.find((value) => value === event.target.value) ?? draft.severity;
                onChange({ ...draft, severity });
              }}
            >
              {ALERT_SEVERITIES.map((severity) => (
                <option key={severity} value={severity}>
                  {t(`alerts.severity.${severity}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Switch
          label={t('alerts.rules.enabled')}
          checked={draft.enabled}
          onChange={(event) => {
            onChange({ ...draft, enabled: event.target.checked });
          }}
        />
      </FormGrid>
    </Modal>
  );
}

function NoiseForm({
  noise,
  editable,
  problems,
  busy,
  onSave,
}: {
  readonly noise: AlertNoise;
  readonly editable: boolean;
  readonly problems: readonly string[];
  readonly busy: boolean;
  readonly onSave: (values: Record<string, unknown>) => void;
}) {
  const { t } = useI18n();
  const ids = useId();
  const [draft, setDraft] = useState<NoiseDraft>(() => noiseDraftOf(noise));
  const update = (change: Partial<NoiseDraft>) => {
    setDraft({ ...draft, ...change });
  };
  const period = (index: number, change: Partial<NoiseDraft['quietPeriods'][number]>) => {
    update({ quietPeriods: draft.quietPeriods.map((entry, at) => (at === index ? { ...entry, ...change } : entry)) });
  };
  return (
    <section aria-labelledby={`${ids}-title`} className="alerts-noise">
      <h3 id={`${ids}-title`}>{t('alerts.noise.title')}</h3>
      <p className="alerts-count">{t('alerts.noise.intro')}</p>
      {problems.length > 0 && (
        <Alert tone="error" title={t('alerts.rules.refusedTitle')}>
          <ul>
            {problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Alert>
      )}
      <FormGrid>
        <Field label={t('alerts.noise.repeat')} help={t('alerts.noise.repeatHelp')}>
          {(control) => (
            <Input
              {...control}
              type="number"
              step="1"
              disabled={!editable}
              value={draft.repeatIntervalMinutes}
              onChange={(event) => {
                update({ repeatIntervalMinutes: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.noise.grouping')} help={t('alerts.noise.groupingHelp')}>
          {(control) => (
            <Input
              {...control}
              type="number"
              step="1"
              disabled={!editable}
              value={draft.groupingSeconds}
              onChange={(event) => {
                update({ groupingSeconds: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.noise.quietMinimum')} help={t('alerts.noise.quietMinimumHelp')}>
          {(control) => (
            <Select
              {...control}
              disabled={!editable}
              value={draft.quietMinimumSeverity}
              onChange={(event) => {
                const severity = ALERT_SEVERITIES.find((value) => value === event.target.value) ?? draft.quietMinimumSeverity;
                update({ quietMinimumSeverity: severity });
              }}
            >
              {ALERT_SEVERITIES.map((severity) => (
                <option key={severity} value={severity}>
                  {t(`alerts.severity.${severity}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
      </FormGrid>
      <h4>{t('alerts.noise.quiet')}</h4>
      <p className="alerts-count">{t('alerts.noise.quietHelp')}</p>
      {draft.quietPeriods.length === 0 && <p>{t('alerts.noise.noQuiet')}</p>}
      {draft.quietPeriods.map((entry, index) => (
        <fieldset key={index} className="alerts-quiet">
          <legend>{t('alerts.noise.period', { number: index + 1 })}</legend>
          <div className="alerts-filters">
            <div className="alerts-filter">
              <label htmlFor={`${ids}-from-${String(index)}`}>{t('alerts.noise.from')}</label>
              <Input
                id={`${ids}-from-${String(index)}`}
                type="time"
                disabled={!editable}
                value={entry.from}
                onChange={(event) => {
                  period(index, { from: event.target.value });
                }}
              />
            </div>
            <div className="alerts-filter">
              <label htmlFor={`${ids}-to-${String(index)}`}>{t('alerts.noise.to')}</label>
              <Input
                id={`${ids}-to-${String(index)}`}
                type="time"
                disabled={!editable}
                value={entry.to}
                onChange={(event) => {
                  period(index, { to: event.target.value });
                }}
              />
            </div>
            {ALERT_DAYS.map((day) => (
              <label key={day} className="alerts-day">
                <input
                  type="checkbox"
                  disabled={!editable}
                  checked={entry.days.includes(day)}
                  onChange={(event) => {
                    period(index, {
                      days: ALERT_DAYS.filter((name) => (name === day ? event.target.checked : entry.days.includes(name))),
                    });
                  }}
                />
                {t(`alerts.noise.days.${day}`)}
              </label>
            ))}
            {editable && (
              <Button
                variant="ghost"
                size="small"
                onClick={() => {
                  update({ quietPeriods: draft.quietPeriods.filter((_, at) => at !== index) });
                }}
              >
                <Icon icon={Trash2} />
                {t('alerts.noise.removePeriod', { number: index + 1 })}
              </Button>
            )}
          </div>
        </fieldset>
      ))}
      {editable && (
        <div className="alerts-actions">
          <Button
            variant="secondary"
            size="small"
            disabled={draft.quietPeriods.length >= MAX_QUIET_PERIODS}
            onClick={() => {
              update({ quietPeriods: [...draft.quietPeriods, { from: '22:00', to: '06:00', days: [...ALERT_DAYS] }] });
            }}
          >
            <Icon icon={Plus} />
            {t('alerts.noise.addPeriod')}
          </Button>
          <Button
            disabled={busy}
            onClick={() => {
              onSave(noiseOfDraft(draft));
            }}
          >
            {t('alerts.noise.save')}
          </Button>
        </div>
      )}
    </section>
  );
}

/**
 * The rule editor (task 317): the rules and noise settings of `alerts`, edited through forms and
 * saved as the `alerts` configuration section with the revision they were read at, so a change made
 * meanwhile by someone else is refused as a conflict. The server validates every save and its
 * messages are shown as they come; a user without `config.change` only reads. Alerts only inform:
 * nothing here acts on the station.
 */
export function RulesPanel({ services = APPLICATION_SERVICES }: { readonly services?: AlertRuleServices }) {
  const { t, formatNumber } = useI18n();
  const toasts = useToast();
  const canChange = useCan('config.change');
  const load = useCallback((signal: AbortSignal) => services.api.getAlertRules({ signal }), [services.api]);
  const rules = useRequest(load);
  const { reload } = rules;
  useEffect(() => {
    window.addEventListener(ALERT_SETTINGS_CHANGED_EVENT, reload);
    return () => {
      window.removeEventListener(ALERT_SETTINGS_CHANGED_EVENT, reload);
    };
  }, [reload]);
  const [editing, setEditing] = useState<{ readonly draft: RuleDraft; readonly creating: boolean } | null>(null);
  const [removing, setRemoving] = useState<AlertRule | null>(null);
  const [busy, setBusy] = useState(false);
  const [problems, setProblems] = useState<readonly string[]>([]);
  const [noiseProblems, setNoiseProblems] = useState<readonly string[]>([]);
  const [conflict, setConflict] = useState(false);

  /** Saves the section with the given rules and noise; `null` on success. */
  const save = async (
    current: AlertRules,
    ruleSet: Record<string, Record<string, unknown>>,
    noise: Record<string, unknown>,
  ): Promise<SaveOutcome> => {
    setBusy(true);
    try {
      // The section is saved whole: what this editor does not show (the channels) stays as it is.
      const { settings } = await services.api.getConfig();
      await services.api.saveConfigSection('alerts', { ...(settings['alerts'] as object), rules: ruleSet, noise }, String(current.revision));
      toasts.notify({ role: 'success', message: t('configuration.saved') });
      setConflict(false);
      reload();
      return null;
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
        reload();
        return { messages: [], conflict: true };
      }
      if (isApiClientError(error) && error.fields.length > 0) {
        return { messages: error.fields.map((field) => issueMessage({ code: field.code }, t, field.message)), conflict: false };
      }
      return { messages: [isApiClientError(error) ? error.message : t('configuration.saveFailed')], conflict: false };
    } finally {
      setBusy(false);
    }
  };

  const withRules = (current: AlertRules, change: (rules: Record<string, Record<string, unknown>>) => void) => {
    const next = rulesBody(current.items);
    change(next);
    return next;
  };

  const saveRule = async (current: AlertRules) => {
    if (editing === null) return;
    const { draft, creating } = editing;
    const outcome = await save(
      current,
      withRules(current, (set) => {
        set[draft.id.trim()] = ruleBody(draft);
      }),
      noiseBody(current.noise),
    );
    if (outcome === null) {
      setEditing(null);
      setProblems([]);
    } else {
      setProblems(outcome.messages);
      if (outcome.conflict && !creating) setEditing(null);
    }
  };

  const toggle = async (current: AlertRules, rule: AlertRule, enabled: boolean) => {
    const outcome = await save(
      current,
      withRules(current, (set) => {
        set[rule.id] = ruleBody({ ...draftOf(rule), enabled });
      }),
      noiseBody(current.noise),
    );
    if (outcome !== null && outcome.messages.length > 0) setNoiseProblems(outcome.messages);
  };

  const remove = async (current: AlertRules, rule: AlertRule) => {
    const outcome = await save(
      current,
      Object.fromEntries(Object.entries(rulesBody(current.items)).filter(([id]) => id !== rule.id)),
      noiseBody(current.noise),
    );
    setRemoving(null);
    if (outcome !== null && outcome.messages.length > 0) setNoiseProblems(outcome.messages);
  };

  const saveNoise = async (current: AlertRules, values: Record<string, unknown>) => {
    const outcome = await save(current, rulesBody(current.items), values);
    setNoiseProblems(outcome === null ? [] : outcome.messages);
  };

  const data = rules.data;
  return (
    <Card>
      <CardHeader title={t('alerts.rules.title')} level={2} />
      <CardBody>
        <p className="alerts-count">{canChange ? t('alerts.rules.intro') : t('alerts.rules.readOnly')}</p>
        {conflict && (
          <Alert tone="attention" title={t('configuration.conflictTitle')}>
            {t('alerts.rules.conflictText')}
          </Alert>
        )}
        {rules.status === 'error' && <ErrorBlock error={rules.error} onRetry={reload} />}
        {rules.status === 'loading' && data === null && <LoadingIndicator />}
        {data !== null && (
          <>
            {data.items.length === 0 ? (
              <EmptyState icon={Plus} title={t('alerts.rules.emptyTitle')}>
                {t('alerts.rules.emptyText')}
              </EmptyState>
            ) : (
              <div className="alerts-table-wrap">
                <table className="alerts-table">
                  <caption className="visually-hidden">{t('alerts.rules.title')}</caption>
                  <thead>
                    <tr>
                      <th scope="col">{t('alerts.rules.id')}</th>
                      <th scope="col">{t('alerts.col.source')}</th>
                      <th scope="col">{t('alerts.rules.condition')}</th>
                      <th scope="col">{t('alerts.detail.threshold')}</th>
                      <th scope="col">{t('alerts.rules.duration')}</th>
                      <th scope="col">{t('alerts.col.severity')}</th>
                      <th scope="col">{t('alerts.rules.enabled')}</th>
                      {canChange && <th scope="col">{t('alerts.col.actions')}</th>}
                    </tr>
                  </thead>
                  <tbody>
                    {data.items.map((rule) => {
                      const unit = specOf(rule.source)?.unit ?? null;
                      return (
                        <tr key={rule.id}>
                          <td>{rule.id}</td>
                          <td>
                            <SourceLabel source={rule.source} />
                            {rule.status === 'notImplemented' && (
                              <>
                                {' '}
                                <Badge>{t('states.notImplemented')}</Badge>
                              </>
                            )}
                          </td>
                          <td>{t(`alerts.rules.conditions.${rule.condition}`)}</td>
                          <td>
                            {rule.threshold === undefined
                              ? t('alerts.none')
                              : `${formatNumber(rule.threshold)}${unit === null ? '' : ` ${unit}`}`}
                          </td>
                          <td>{hasDuration(rule.condition) ? t('alerts.rules.seconds', { count: formatNumber(rule.forSeconds) }) : t('alerts.none')}</td>
                          <td>
                            <Badge tone={severityTone(rule.severity)}>{t(`alerts.severity.${rule.severity}`)}</Badge>
                          </td>
                          <td>
                            {canChange ? (
                              <Switch
                                label={t('alerts.rules.enabledRule', { id: rule.id })}
                                checked={rule.enabled}
                                disabled={busy}
                                onChange={(event) => {
                                  void toggle(data, rule, event.target.checked);
                                }}
                              />
                            ) : rule.enabled ? (
                              t('alerts.rules.on')
                            ) : (
                              t('alerts.rules.off')
                            )}
                          </td>
                          {canChange && (
                            <td>
                              <div className="alerts-actions">
                                <Button
                                  variant="secondary"
                                  size="small"
                                  aria-label={t('alerts.rules.editRule', { id: rule.id })}
                                  onClick={() => {
                                    setProblems([]);
                                    setEditing({ draft: draftOf(rule), creating: false });
                                  }}
                                >
                                  <Icon icon={Pencil} />
                                  {t('common.edit')}
                                </Button>
                                <Button
                                  variant="ghost"
                                  size="small"
                                  aria-label={t('alerts.rules.deleteRule', { id: rule.id })}
                                  onClick={() => {
                                    setRemoving(rule);
                                  }}
                                >
                                  <Icon icon={Trash2} />
                                  {t('common.delete')}
                                </Button>
                              </div>
                            </td>
                          )}
                        </tr>
                      );
                    })}
                  </tbody>
                </table>
              </div>
            )}
            {canChange && (
              <div className="alerts-actions alerts-add">
                <Button
                  onClick={() => {
                    setProblems([]);
                    setEditing({ draft: newDraft(), creating: true });
                  }}
                >
                  <Icon icon={Plus} />
                  {t('alerts.rules.add')}
                </Button>
              </div>
            )}
            <NoiseForm
              key={JSON.stringify(data.noise)}
              noise={data.noise}
              editable={canChange}
              problems={noiseProblems}
              busy={busy}
              onSave={(values) => {
                void saveNoise(data, values);
              }}
            />
            {editing !== null && (
              <RuleForm
                draft={editing.draft}
                creating={editing.creating}
                problems={problems}
                busy={busy}
                onChange={(draft) => {
                  setEditing({ ...editing, draft });
                }}
                onSave={() => {
                  void saveRule(data);
                }}
                onClose={() => {
                  setEditing(null);
                }}
              />
            )}
            <ConfirmDialog
              open={removing !== null}
              tone="danger"
              title={t('alerts.rules.deleteTitle')}
              message={t('alerts.rules.deleteText', { id: removing?.id ?? '' })}
              confirmLabel={t('common.delete')}
              cancelLabel={t('common.cancel')}
              closeLabel={t('common.close')}
              onCancel={() => {
                setRemoving(null);
              }}
              onConfirm={() => {
                if (removing !== null) void remove(data, removing);
              }}
            />
          </>
        )}
      </CardBody>
    </Card>
  );
}
