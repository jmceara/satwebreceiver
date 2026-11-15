// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { PipelineCommand, PipelineDetail, PipelineStage, PipelineSummary } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardFooter } from '../../components/CardFooter';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { ParameterFields } from './ParameterFields';
import { type Draft, draftKey, draftOf, isActive, pendingChanges } from './parameters';
import { PipelineStateBadge, useReasonText, useTimeText } from './PipelineState';
import { lastErrorSummary, presentPipelineError } from './presentError';
import type { PipelineServices } from './usePipelines';

interface Failure {
  readonly title: string;
  readonly message: string;
}

const COMMANDS: readonly PipelineCommand[] = ['start', 'stop', 'restart'];

function Stages({ stages }: { readonly stages: readonly PipelineStage[] }) {
  const { t } = useI18n();
  if (stages.length === 0) return <p className="pipeline-muted">{t('pipelines.noStages')}</p>;
  return (
    <div className="pipeline-table-wrap">
      <table className="pipeline-table">
        <thead>
          <tr>
            <th scope="col">{t('pipelines.stageId')}</th>
            <th scope="col">{t('pipelines.stageKind')}</th>
            <th scope="col">{t('pipelines.stageName')}</th>
            <th scope="col">{t('pipelines.stageState')}</th>
          </tr>
        </thead>
        <tbody>
          {stages.map((stage) => (
            <tr key={stage.id}>
              <th scope="row">
                <code>{stage.id}</code>
              </th>
              <td>
                <code>{stage.kind}</code>
              </td>
              <td>
                {stage.name === null && stage.version === null ? (
                  <span className="pipeline-muted">{t('pipelines.notBuilt')}</span>
                ) : (
                  <>
                    {stage.name ?? '—'} <span className="pipeline-mono">{stage.version ?? ''}</span>
                  </>
                )}
              </td>
              <td>
                {stage.state === null ? (
                  <span className="pipeline-muted">{t('pipelines.noStageState')}</span>
                ) : (
                  <PipelineStateBadge state={stage.state} />
                )}
              </td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function History({ detail }: { readonly detail: PipelineDetail }) {
  const { t } = useI18n();
  const reasonText = useReasonText();
  const timeText = useTimeText();
  if (detail.history.length === 0) return <p className="pipeline-muted">{t('pipelines.historyEmpty')}</p>;
  const newestFirst = [...detail.history].sort((a, b) => b.sequence - a.sequence);
  return (
    <ol className="pipeline-history" aria-label={t('pipelines.historyLabel')}>
      {newestFirst.map((transition) => (
        <li key={transition.sequence}>
          <span className="pipeline-mono">{timeText(transition.time)}</span>{' '}
          <strong>{transition.stage ?? t('pipelines.wholePipeline')}</strong>{' '}
          <span>
            {transition.previous} → {transition.next}
          </span>
          {transition.reason !== null && <span className="pipeline-muted"> · {reasonText(transition.reason)}</span>}
        </li>
      ))}
    </ol>
  );
}

interface PipelineDetailCardProps {
  readonly services: PipelineServices;
  /** The instance as the live list shows it. */
  readonly summary: PipelineSummary;
  /** Called after a command or a parameter change, so the list is read again. */
  readonly onChanged: () => void;
}

/**
 * One instance in full: its state and commands, its stages, the parameters of each stage as a form
 * and the history of its state. The detail is read again whenever the live list says the state of
 * the instance changed.
 */
export function PipelineDetailCard({ services, summary, onChanged }: PipelineDetailCardProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const toasts = useToast();
  const timeText = useTimeText();
  const { api } = services;
  const { name } = summary;
  const stateMark = JSON.stringify([summary.state, summary.lastError, summary.restartNeeded]);
  const load = useCallback(
    (signal: AbortSignal) => api.getPipeline(name, { signal }),
    // The mark makes the detail load again when the state of the instance changes.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, name, stateMark],
  );
  const request = useRequest(load);
  const [applied, setApplied] = useState<PipelineDetail | null>(null);
  const [seen, setSeen] = useState(request.data);
  if (seen !== request.data) {
    setSeen(request.data);
    setApplied(null);
  }
  const [pending, setPending] = useState<PipelineCommand | 'save' | null>(null);
  const [failure, setFailure] = useState<Failure | null>(null);
  const [drafts, setDrafts] = useState<Readonly<Record<string, Draft>>>({});

  const detail = applied ?? request.data;
  if (detail === null) {
    return (
      <Card>
        <CardBody>
          {request.status === 'error' ? <ErrorBlock error={request.error} onRetry={request.reload} /> : <LoadingIndicator />}
        </CardBody>
      </Card>
    );
  }

  const state = applied === null ? summary.state : applied.state;
  const lastError = applied === null ? summary.lastError : applied.lastError;
  const restartNeeded = (applied === null ? summary.restartNeeded : applied.restartNeeded) === true;
  const active = isActive(state.name);
  const busy = pending !== null;
  const { changes, problems } = pendingChanges(detail.stages, drafts, state.name);
  const withParameters = detail.stages.filter((stage) => stage.parameters.length > 0);

  const run = async (command: PipelineCommand) => {
    setPending(command);
    setFailure(null);
    try {
      setApplied(await api.commandPipeline(name, command));
      toasts.notify({ role: 'success', message: t(`pipelines.done.${command}`) });
    } catch (error) {
      setFailure({ title: t('pipelines.commandFailed'), message: presentPipelineError(error, i18n) });
    } finally {
      setPending(null);
      onChanged();
    }
  };

  const save = async () => {
    setPending('save');
    setFailure(null);
    try {
      setApplied(await api.changePipelineParameters(name, changes));
      setDrafts({});
      toasts.notify({ role: 'success', message: t('pipelines.saved') });
    } catch (error) {
      setFailure({ title: t('pipelines.saveFailed'), message: presentPipelineError(error, i18n) });
    } finally {
      setPending(null);
      onChanged();
    }
  };

  const edit = (key: string, draft: Draft) => {
    setDrafts((current) => ({ ...current, [key]: draft }));
  };
  // A field edited back to the value in effect is no longer a change.
  const settle = (stage: PipelineStage) => (key: string, draft: Draft) => {
    const parameter = stage.parameters.find((candidate) => draftKey(stage.id, candidate.key) === key);
    if (parameter !== undefined && draft === draftOf(parameter)) {
      setDrafts((current) => {
        return Object.fromEntries(Object.entries(current).filter(([entry]) => entry !== key));
      });
    } else {
      edit(key, draft);
    }
  };

  return (
    <Card>
      <CardHeader
        title={t('pipelines.detailTitle', { name })}
        subtitle={
          <>
            <code>{detail.plugin}</code> / <code>{detail.pipeline}</code> · {t('pipelines.since', { time: timeText(state.since) })}
          </>
        }
        actions={
          <div role="group" aria-label={t('pipelines.actionsLabel')} className="pipeline-actions">
            {COMMANDS.map((command) => (
              <Button
                key={command}
                variant={command === 'start' ? 'primary' : 'secondary'}
                disabled={busy || (command === 'start' && active)}
                onClick={() => void run(command)}
              >
                {t(`pipelines.${command}`)}
              </Button>
            ))}
          </div>
        }
      />
      <CardBody>
        <div className="pipeline-state-line">
          <PipelineStateBadge state={state} />
          {busy && (
            <span role="status" className="pipeline-muted">
              {t('pipelines.working')}
            </span>
          )}
        </div>
        {failure !== null && (
          <Alert tone="error" title={failure.title}>
            {failure.message}
          </Alert>
        )}
        {request.status === 'error' && <ErrorBlock error={request.error} onRetry={request.reload} />}
        {restartNeeded && (
          <Alert tone="attention" title={t('pipelines.restartNeeded')}>
            {t('pipelines.restartNeededText')}
          </Alert>
        )}
        {lastError !== null && (
          <Alert tone="attention" title={t('pipelines.lastErrorTitle')}>
            <p>
              {lastErrorSummary(lastError, i18n)} <span className="pipeline-muted">{t('pipelines.lastErrorAt', { time: timeText(lastError.time) })}</span>
            </p>
            <code className="pipeline-technical">
              {lastError.code}: {lastError.message}
            </code>
          </Alert>
        )}

        <h3 className="pipeline-subtitle">{t('pipelines.stages')}</h3>
        <Stages stages={detail.stages} />

        <h3 className="pipeline-subtitle">{t('pipelines.parameters')}</h3>
        {withParameters.length === 0 ? (
          <p className="pipeline-muted">{t('pipelines.noParameters')}</p>
        ) : (
          withParameters.map((stage) => (
            <fieldset key={stage.id} className="pipeline-stage-parameters">
              <legend>{t('pipelines.parametersOf', { stage: stage.id })}</legend>
              <ParameterFields
                stage={stage}
                state={state.name}
                drafts={drafts}
                problems={problems}
                busy={busy}
                onChange={settle(stage)}
              />
            </fieldset>
          ))
        )}

        <h3 className="pipeline-subtitle">{t('pipelines.history')}</h3>
        <History detail={detail} />
      </CardBody>
      {withParameters.length > 0 && (
        <CardFooter>
          <span className="pipeline-muted">{t('pipelines.changes', { count: changes.length })}</span>
          <Button variant="primary" disabled={busy || changes.length === 0 || problems.size > 0} onClick={() => void save()}>
            {t('pipelines.save')}
          </Button>
        </CardFooter>
      )}
    </Card>
  );
}
