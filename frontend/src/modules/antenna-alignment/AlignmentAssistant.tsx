// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { socket as applicationSocket } from '../../api';
import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { AlignmentAssistantSession, OrbitalOverview, Pointing } from '../../api/types';
import { isApiClientError } from '../../api/errors';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { AlignmentLog } from './AlignmentLog';
import { LiveQuality } from './AssistantLive';
import { CheckList, ReceiverChecks, useReceiver, type ReceiverApi } from './AssistantChecks';
import { QualityText, ResultsStatus, ResultsTable, useSessionResults, type ResultsApi } from './AssistantResults';
import { STEP_COUNT, STEP_IDS, SUMMARY_PREFIX, noneBlocked, pointingChecks, stationCheck, type Check, type StepId } from './assistantModel';
import { PointingFailure, PointingPage, type PointingApi } from './PointingPage';
import { SignalPage, type SignalServices } from './SignalPage';
import type { AlignmentSignalServices } from './useAlignmentSignal';
import type { TonePlayerFactory } from './alignmentTone';
import { pointingQuery } from './pointingModel';
import { isRegistered } from './stationModel';

export type AssistantApi = PointingApi &
  ResultsApi &
  ReceiverApi &
  Pick<ApiClient, 'getAlignmentAssistant' | 'putAlignmentAssistant' | 'clearAlignmentAssistant' | 'recordAlignment' | 'deleteAlignmentEntry'>;

/** The tabs of the module the assistant sends the operator to. */
export type AssistantTab = 'station' | 'satellite' | 'orbit' | 'phone' | 'signal';

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

/** Whether the screen is a phone's: the pointing and the signal steps then open the phone pages instead of embedding the wide ones. */
export function isCompactScreen(): boolean {
  try {
    return typeof window !== 'undefined' && typeof window.matchMedia === 'function' && window.matchMedia('(max-width: 640px)').matches;
  } catch {
    return false;
  }
}

interface Props {
  readonly api: AssistantApi;
  readonly signal?: SignalServices | undefined;
  readonly tone?: TonePlayerFactory | undefined;
  /** What keeps the spectrum measuring in the recording step; the signal services or the application's when absent. */
  readonly live?: AlignmentSignalServices | undefined;
  /** Forces the phone layout (or the wide one); the screen decides when absent. */
  readonly compact?: boolean | undefined;
  readonly onOpenTab?: ((tab: AssistantTab) => void) | undefined;
  /** Opens the field mode of the Signal tab. */
  readonly onOpenField?: (() => void) | undefined;
}

/** The alignment assistant (task 115): the eight steps of `docs/requirements/antenna.md`, embedding the pages of the earlier tasks. */
export function AlignmentAssistant(props: Props) {
  const { api } = props;
  const loadSession = useCallback((signal: AbortSignal) => api.getAlignmentAssistant({ signal }), [api]);
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadOverview = useCallback((signal: AbortSignal) => api.getOrbital({ signal }), [api]);
  const session = useRequest(loadSession);
  const config = useRequest(loadConfig);
  const overview = useRequest(loadOverview);
  if (session.data === null) {
    return session.status === 'error' ? <ErrorBlock error={session.error} onRetry={session.reload} /> : <LoadingIndicator />;
  }
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  if (overview.data === null) {
    return overview.status === 'error' ? <ErrorBlock error={overview.error} onRetry={overview.reload} /> : <LoadingIndicator />;
  }
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  return <AssistantView {...props} initial={session.data.session} registered={isRegistered(antenna.station)} overview={overview.data} onStationChanged={config.reload} />;
}

interface ViewProps extends Props {
  readonly initial: AlignmentAssistantSession | null;
  readonly registered: boolean;
  readonly overview: OrbitalOverview;
  readonly onStationChanged: () => void;
}

function AssistantView({ api, signal, tone, live, compact, onOpenTab, onOpenField, initial, registered, overview, onStationChanged }: ViewProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const canManage = useCan('antenna.manage');
  const wide = !(compact ?? isCompactScreen());
  const [session, setSession] = useState<AlignmentAssistantSession | null>(initial);
  const [step, setStep] = useState(initial?.step ?? 1);
  const [started, setStarted] = useState(initial !== null);
  const [satellite, setSatellite] = useState(initial?.satellite ?? '');
  const [reviewing, setReviewing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [failure, setFailure] = useState<unknown>(null);
  const [resultsKey, setResultsKey] = useState(0);

  const load = useCallback(
    (abort: AbortSignal): Promise<Pointing | null> => (satellite === '' ? Promise.resolve(null) : api.getPointing(pointingQuery(satellite, undefined), { signal: abort })),
    [api, satellite],
  );
  const pointing = useRequest(load);
  const receiver = useReceiver(api);
  const results = useSessionResults(api, satellite === '' ? null : satellite, session?.startedAt ?? null, resultsKey);

  /** Stores where the operator is. Without the permission the steps still move, they are just not kept. */
  const persist = async (next: { readonly step: number; readonly satellite: string; readonly completed?: boolean }) => {
    if (!canManage) return;
    setSaving(true);
    setFailure(null);
    try {
      const answer = await api.putAlignmentAssistant({
        step: next.step,
        ...(next.satellite === '' ? {} : { satellite: next.satellite }),
        ...(next.completed === true ? { completed: true } : {}),
      });
      setSession(answer.session);
    } catch (error) {
      setFailure(error);
    } finally {
      setSaving(false);
    }
  };

  const go = (next: number, chosen: string = satellite) => {
    const bounded = Math.min(Math.max(next, 1), STEP_COUNT);
    setStep(bounded);
    setStarted(true);
    setReviewing(true);
    if (bounded === 3) pointing.reload();
    if (bounded >= 6) setResultsKey((key) => key + 1);
    void persist({ step: bounded, satellite: chosen });
  };

  const startOver = async () => {
    setSaving(true);
    setFailure(null);
    try {
      if (canManage) await api.clearAlignmentAssistant();
      setSession(null);
      setStep(1);
      setStarted(false);
      setSatellite('');
      setReviewing(false);
    } catch (error) {
      setFailure(error);
    } finally {
      setSaving(false);
    }
  };

  const open = (tab: AssistantTab) => () => {
    onOpenTab?.(tab);
  };

  const pointingData = pointing.status === 'error' ? null : pointing.data;
  const pointingCode = pointing.status === 'error' && isApiClientError(pointing.error) ? pointing.error.code : null;
  const checkList: Check[] = [stationCheck(registered), ...pointingChecks(pointingData, pointingCode)];
  const stepId: StepId = STEP_IDS[step - 1] ?? 'satellite';
  const complete = session?.completedAt != null && !reviewing;

  const reason = ((): string | null => {
    if (stepId === 'satellite' && satellite === '') return t('antennaAlignment.assistant.blocked.satellite');
    if (stepId === 'location' && !registered) return t('antennaAlignment.assistant.blocked.location');
    if (stepId === 'pointing') {
      if (pointingData === null) return t('antennaAlignment.assistant.blocked.pointing');
      if (!noneBlocked(checkList)) return t('antennaAlignment.assistant.blocked.notVisible');
    }
    return null;
  })();

  if (!started) {
    return (
      <Card>
        <CardHeader title={t('antennaAlignment.assistant.title')} />
        <CardBody>
          <p>{t('antennaAlignment.assistant.intro')}</p>
          <ol className="assistant-list">
            {STEP_IDS.map((id) => (
              <li key={id}>{t(`antennaAlignment.assistant.steps.${id}.title` as TranslationKey)}</li>
            ))}
          </ol>
          {!canManage && <Alert tone="info">{t('antennaAlignment.assistant.viewOnly')}</Alert>}
          <div className="form-actions">
            <Button variant="primary" disabled={saving} onClick={() => { go(1); }}>
              {t('antennaAlignment.assistant.start')}
            </Button>
          </div>
          {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
        </CardBody>
      </Card>
    );
  }

  if (complete) {
    return (
      <Card>
        <CardHeader title={t('antennaAlignment.assistant.done.title')} />
        <CardBody>
          <p role="status">{t('antennaAlignment.assistant.done.text')}</p>
          <ResultsStatus log={results.log} />
          <BestAlignment best={results.best} />
          <div className="form-actions">
            <Button variant="secondary" onClick={() => { setReviewing(true); }}>
              {t('antennaAlignment.assistant.done.review')}
            </Button>
            <Button variant="primary" disabled={saving} onClick={() => void startOver()}>
              {t('antennaAlignment.assistant.done.again')}
            </Button>
          </div>
          {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
        </CardBody>
      </Card>
    );
  }

  return (
    <div className="assistant-page">
      <Card>
        <CardHeader title={t('antennaAlignment.assistant.title')} subtitle={t('antennaAlignment.assistant.progress', { step, total: STEP_COUNT })} />
        <CardBody>
          <ol className="assistant-steps" aria-label={t('antennaAlignment.assistant.stepsLabel')}>
            {STEP_IDS.map((id, index) => {
              const number = index + 1;
              const label = t(`antennaAlignment.assistant.steps.${id}.title` as TranslationKey);
              return (
                <li key={id} aria-current={number === step ? 'step' : undefined} data-testid={`step-${id}`}>
                  <button
                    type="button"
                    className="assistant-step"
                    disabled={number > step}
                    onClick={() => {
                      go(number);
                    }}
                  >
                    <span className="assistant-step-number">{number}</span>
                    <span>{label}</span>
                    {number === step && <span className="visually-hidden"> {t('antennaAlignment.assistant.current')}</span>}
                  </button>
                </li>
              );
            })}
          </ol>
          {!canManage && <Alert tone="info">{t('antennaAlignment.assistant.viewOnly')}</Alert>}
          {failure !== null && <Alert tone="error">{presentApiError(failure, i18n).message}</Alert>}
        </CardBody>
      </Card>

      <Card>
        <CardHeader title={t(`antennaAlignment.assistant.steps.${stepId}.title` as TranslationKey)} />
        <CardBody>
          <p>{t(`antennaAlignment.assistant.steps.${stepId}.text` as TranslationKey)}</p>
          {stepId === 'satellite' && (
            <>
              <Field label={t('antennaAlignment.pointing.satelliteLabel')} help={t('antennaAlignment.assistant.satelliteHelp')}>
                {(control) => (
                  <Select
                    {...control}
                    value={satellite}
                    onChange={(event) => {
                      setSatellite(event.target.value);
                      void persist({ step, satellite: event.target.value });
                    }}
                  >
                    {satellite === '' && <option value="">{t('antennaAlignment.pointing.satelliteNone')}</option>}
                    {satellite !== '' && !overview.satellites.some((entry) => entry.id === satellite) && <option value={satellite}>{satellite}</option>}
                    {overview.satellites.map((entry) => (
                      <option key={entry.id} value={entry.id}>
                        {entry.name}
                      </option>
                    ))}
                  </Select>
                )}
              </Field>
              <div className="form-actions">
                <Button variant="secondary" onClick={open('satellite')}>
                  {t('antennaAlignment.assistant.openSatellite')}
                </Button>
              </div>
            </>
          )}
          {stepId === 'location' && (
            <>
              <CheckList checks={[stationCheck(registered)]} label={t('antennaAlignment.assistant.checks.label')} />
              <div className="form-actions">
                <Button variant="secondary" onClick={open('station')}>
                  {t('antennaAlignment.assistant.openStation')}
                </Button>
                <Button variant="secondary" onClick={open('phone')}>
                  {t('antennaAlignment.assistant.openPhone')}
                </Button>
                <Button variant="secondary" onClick={onStationChanged}>
                  {t('antennaAlignment.assistant.recheck')}
                </Button>
              </div>
            </>
          )}
          {stepId === 'pointing' && (
            <>
              <CheckList checks={checkList} label={t('antennaAlignment.assistant.checks.label')} />
              {pointing.status === 'error' && (
                <PointingFailure error={pointing.error} onOpenTab={(tab) => { onOpenTab?.(tab); }} />
              )}
              {pointing.status === 'loading' && <LoadingIndicator />}
              <div className="form-actions">
                <Button variant="secondary" onClick={pointing.reload}>
                  {t('antennaAlignment.assistant.recalculate')}
                </Button>
                <Button variant="secondary" onClick={open('orbit')}>
                  {t('antennaAlignment.assistant.openOrbit')}
                </Button>
              </div>
            </>
          )}
          {stepId === 'angles' &&
            (wide ? (
              <PointingPage api={api} satellite={satellite === '' ? undefined : satellite} onOpenTab={(tab) => { onOpenTab?.(tab); }} />
            ) : (
              <div className="form-actions">
                <Button variant="primary" onClick={open('phone')}>
                  {t('antennaAlignment.assistant.openPhonePointing')}
                </Button>
              </div>
            ))}
          {stepId === 'signal' && (
            <>
              <ReceiverChecks checks={receiver.checks} reading={receiver.reading} unread={receiver.unread} />
              {wide ? (
                <SignalPage {...(signal === undefined ? {} : { services: signal })} {...(tone === undefined ? {} : { tone })} hideLog />
              ) : (
                <div className="form-actions">
                  <Button variant="primary" onClick={onOpenField}>
                    {t('antennaAlignment.assistant.openField')}
                  </Button>
                </div>
              )}
            </>
          )}
          {stepId === 'record' && (
            <>
              <LiveQuality services={live ?? signal ?? { api, socket: applicationSocket }} device={receiver.deviceId} />
              <AlignmentLog services={{ api }} device={receiver.deviceId} defaultSatellite={satellite} />
            </>
          )}
          {stepId === 'compare' && (
            <>
              <ResultsStatus log={results.log} />
              <ResultsTable scored={results.scored} best={results.best} />
              <p className="field-note">{t('antennaAlignment.assistant.results.note')}</p>
            </>
          )}
          {stepId === 'best' && (
            <BestStep
              api={api}
              satellite={satellite}
              results={results}
              saving={saving}
              onFinish={async (summary) => {
                setSaving(true);
                setFailure(null);
                try {
                  if (summary !== null && canManage) await api.recordAlignment(summary);
                  if (canManage) {
                    const answer = await api.putAlignmentAssistant({ step: STEP_COUNT, ...(satellite === '' ? {} : { satellite }), completed: true });
                    setSession(answer.session);
                  }
                  setReviewing(false);
                  setResultsKey((key) => key + 1);
                } catch (error) {
                  setFailure(error);
                } finally {
                  setSaving(false);
                }
              }}
            />
          )}
          {reason !== null && (
            <p className="field-note" data-testid="assistant-blocked">
              {reason}
            </p>
          )}
          <div className="form-actions assistant-nav">
            <Button
              variant="secondary"
              disabled={step <= 1 || saving}
              onClick={() => {
                go(step - 1);
              }}
            >
              {t('antennaAlignment.assistant.back')}
            </Button>
            {step < STEP_COUNT && (
              <Button
                variant="primary"
                disabled={reason !== null || saving}
                onClick={() => {
                  go(step + 1);
                }}
              >
                {t('antennaAlignment.assistant.next')}
              </Button>
            )}
          </div>
        </CardBody>
      </Card>
    </div>
  );
}

/** The best alignment found: its angles, its quality with the source and its notes. */
function BestAlignment({ best }: { readonly best: ReturnType<typeof useSessionResults>['best'] }) {
  const { t, formatNumber } = useI18n();
  if (best === null) return <p data-testid="best-none">{t('antennaAlignment.assistant.best.none')}</p>;
  const degrees = (value: number | null) => (value === null ? '—' : t('antennaAlignment.log.degrees', { value: formatNumber(value) }));
  return (
    <dl className="assistant-best" data-testid="best-alignment">
      <dt>{t('antennaAlignment.log.azimuth')}</dt>
      <dd>{degrees(best.entry.azimuthDeg)}</dd>
      <dt>{t('antennaAlignment.log.elevation')}</dt>
      <dd>{degrees(best.entry.elevationDeg)}</dd>
      <dt>{t('antennaAlignment.log.skew')}</dt>
      <dd>{degrees(best.entry.skewDeg)}</dd>
      <dt>{t('antennaAlignment.assistant.results.qualityColumn')}</dt>
      <dd>
        <QualityText item={best} />
      </dd>
      <dt>{t('antennaAlignment.log.notes')}</dt>
      <dd>{best.entry.notes === '' ? '—' : best.entry.notes}</dd>
    </dl>
  );
}

interface BestStepProps {
  readonly api: AssistantApi;
  readonly satellite: string;
  readonly results: ReturnType<typeof useSessionResults>;
  readonly saving: boolean;
  readonly onFinish: (summary: { satellite?: string; azimuthDeg?: number; elevationDeg?: number; skewDeg?: number; notes: string } | null) => Promise<void>;
}

/** The last step: the best alignment and the completion, whose summary is saved to the alignment log. */
function BestStep({ satellite, results, saving, onFinish }: BestStepProps) {
  const { t, formatNumber } = useI18n();
  const canManage = useCan('antenna.manage');
  const { best } = results;
  const summary = () => {
    if (best === null) return null;
    const { entry, percent } = best;
    const degrees = (value: number | null) => (value === null ? '—' : formatNumber(value));
    return {
      ...(satellite === '' ? {} : { satellite }),
      ...(entry.azimuthDeg === null ? {} : { azimuthDeg: entry.azimuthDeg }),
      ...(entry.elevationDeg === null ? {} : { elevationDeg: entry.elevationDeg }),
      ...(entry.skewDeg === null ? {} : { skewDeg: entry.skewDeg }),
      notes: `${SUMMARY_PREFIX} ${t('antennaAlignment.assistant.best.summaryNote', {
        azimuth: degrees(entry.azimuthDeg),
        elevation: degrees(entry.elevationDeg),
        skew: degrees(entry.skewDeg),
        quality: percent === null ? '—' : String(percent),
        count: results.scored.length,
      })}`,
    };
  };
  return (
    <>
      <ResultsStatus log={results.log} />
      <BestAlignment best={best} />
      <p className="field-note">{t('antennaAlignment.assistant.best.summaryHelp')}</p>
      {canManage && (
        <div className="form-actions">
          <Button variant="primary" disabled={saving} onClick={() => void onFinish(summary())}>
            {best === null ? t('antennaAlignment.assistant.best.finish') : t('antennaAlignment.assistant.best.saveAndFinish')}
          </Button>
        </div>
      )}
    </>
  );
}
