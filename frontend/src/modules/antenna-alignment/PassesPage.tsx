// SPDX-License-Identifier: GPL-3.0-or-later

import { CalendarX2 } from 'lucide-react';
import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { Pass, PassPrediction, PassSatellite } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useOrbitText } from './OrbitReports';
import { PassSkyPlot } from './PassSkyPlot';
import {
  ALL_SATELLITES,
  clockText,
  minElevationOf,
  minutesAndSeconds,
  nextPass,
  passesQuery,
  passesTabForError,
  type PassesTab,
} from './passesModel';

export type PassesApi = Pick<ApiClient, 'getPasses'>;

/** The countdown is redrawn every second. */
const TICK_MS = 1000;

/** A typed frequency in MHz as hertz: `undefined` when empty, `null` when it is not a positive number. */
function frequencyOf(text: string): number | null | undefined {
  const value = text.trim().replace(',', '.');
  if (value === '') return undefined;
  if (!/^\d+(\.\d+)?$/u.test(value)) return null;
  const hertz = Number(value) * 1e6;
  return hertz > 0 && hertz <= 1e11 ? hertz : null;
}

/** The Passes page (task 208): the upcoming passes of the satellites over the registered station, with the sky path of one. */
export function PassesPage({ api, onOpenTab }: { readonly api: PassesApi; readonly onOpenTab?: ((tab: PassesTab) => void) | undefined }) {
  const i18n = useI18n();
  const { t } = i18n;
  const [satellite, setSatellite] = useState(ALL_SATELLITES);
  const [minText, setMinText] = useState('');
  const [appliedMin, setAppliedMin] = useState<number | undefined>(undefined);
  const [frequencyText, setFrequencyText] = useState('');
  const [appliedFrequency, setAppliedFrequency] = useState<number | null>(null);
  const [known, setKnown] = useState<readonly PassSatellite[]>([]);
  const [selected, setSelected] = useState<number>(0);
  const [nowMs, setNowMs] = useState(() => Date.now());

  const load = useCallback(
    (signal: AbortSignal) => api.getPasses(passesQuery(satellite, appliedMin, appliedFrequency), { signal }),
    [api, satellite, appliedMin, appliedFrequency],
  );
  const request = useRequest(load);
  const data: PassPrediction | null = request.status === 'error' ? null : request.data;

  // The satellite list of the filter keeps every satellite seen, so choosing one does not empty the list; a new answer
  // shows its first pass. Adjusted while rendering, when the answer changes.
  const [seen, setSeen] = useState<PassPrediction | null>(null);
  if (data !== null && data !== seen) {
    setSeen(data);
    const merged = [...known];
    for (const item of data.satellites) if (!merged.some((other) => other.id === item.id)) merged.push(item);
    setKnown(merged);
    setSelected(0);
  }

  // The countdown: stopped when the tab is left (the effect is cleaned up).
  useEffect(() => {
    const timer = setInterval(() => {
      setNowMs(Date.now());
    }, TICK_MS);
    return () => {
      clearInterval(timer);
    };
  }, []);

  const minProblem = minElevationOf(minText) === null ? t('antennaAlignment.passes.minElevationInvalid') : undefined;
  const frequencyProblem = frequencyOf(frequencyText) === null ? t('antennaAlignment.passes.frequencyInvalid') : undefined;

  return (
    <div className="passes-page">
      <Card>
        <CardHeader
          title={t('antennaAlignment.passes.title')}
          actions={
            <Button variant="primary" disabled={request.status === 'loading'} onClick={request.reload}>
              {request.status === 'loading' ? t('antennaAlignment.passes.refreshing') : t('antennaAlignment.passes.refresh')}
            </Button>
          }
        />
        <CardBody>
          <p>{t('antennaAlignment.passes.intro')}</p>
          <div className="pointing-controls">
            <Field label={t('antennaAlignment.passes.satelliteLabel')}>
              {(control) => (
                <Select
                  {...control}
                  value={satellite}
                  onChange={(event) => {
                    setSatellite(event.target.value);
                  }}
                >
                  <option value={ALL_SATELLITES}>{t('antennaAlignment.passes.satelliteAll')}</option>
                  {known.map((item) => (
                    <option key={item.id} value={item.id}>
                      {item.name}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field
              label={t('antennaAlignment.passes.minElevationLabel')}
              help={t('antennaAlignment.passes.minElevationHelp')}
              error={minProblem}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="decimal"
                  autoComplete="off"
                  value={minText}
                  onChange={(event) => {
                    const text = event.target.value;
                    setMinText(text);
                    const parsed = minElevationOf(text);
                    if (parsed !== null) setAppliedMin(parsed);
                  }}
                />
              )}
            </Field>
            <Field
              label={t('antennaAlignment.passes.frequencyLabel')}
              help={t('antennaAlignment.passes.frequencyHelp')}
              error={frequencyProblem}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="decimal"
                  autoComplete="off"
                  value={frequencyText}
                  onChange={(event) => {
                    const text = event.target.value;
                    setFrequencyText(text);
                    const parsed = frequencyOf(text);
                    if (parsed !== null) setAppliedFrequency(parsed ?? null);
                  }}
                />
              )}
            </Field>
          </div>
        </CardBody>
      </Card>

      {request.status === 'error' && <PassesFailure error={request.error} onOpenTab={onOpenTab} />}
      {request.status === 'loading' && data === null && <LoadingIndicator />}
      {data !== null && (
        <div className="passes-result" aria-busy={request.status === 'loading'} data-testid="passes-result">
          <Results data={data} nowMs={nowMs} selected={selected} onSelect={setSelected} />
        </div>
      )}
    </div>
  );
}

function Results({
  data,
  nowMs,
  selected,
  onSelect,
}: {
  readonly data: PassPrediction;
  readonly nowMs: number;
  readonly selected: number;
  readonly onSelect: (index: number) => void;
}) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const orbitText = useOrbitText();
  const nameOf = (id: string) => data.satellites.find((item) => item.id === id)?.name ?? id;
  const local = (time: string) => formatDateTime(new Date(time), 'local');
  const degrees = (value: number | null, digits = 0) =>
    value === null
      ? t('antennaAlignment.passes.zenith')
      : t('antennaAlignment.passes.degrees', { value: formatNumber(value, { maximumFractionDigits: digits }) });
  const duration = (seconds: number) => t('antennaAlignment.passes.duration', minutesAndSeconds(seconds));
  const next = nextPass(data.passes, nowMs);
  const pass: Pass | undefined = data.passes[selected] ?? data.passes[0];

  return (
    <>
      <Card>
        <CardHeader title={t('antennaAlignment.passes.nextTitle')} />
        <CardBody>
          <p className="field-note">
            {t('antennaAlignment.passes.estimateNote', {
              from: local(data.from),
              to: local(data.to),
              min: formatNumber(data.minElevationDeg, { maximumFractionDigits: 1 }),
            })}
          </p>
          <p className="passes-countdown" role="timer" data-testid="passes-countdown">
            {next.kind === 'none' && t('antennaAlignment.passes.noneInWindow')}
            {next.kind === 'next' &&
              t('antennaAlignment.passes.countdownNext', { name: nameOf(next.pass.satelliteId), time: clockText(next.seconds) })}
            {next.kind === 'now' &&
              t('antennaAlignment.passes.countdownNow', { name: nameOf(next.pass.satelliteId), time: clockText(next.seconds) })}
          </p>
          {data.truncated && <p className="field-note">{t('antennaAlignment.passes.truncated', { count: data.passes.length })}</p>}
        </CardBody>
      </Card>

      <Card>
        <CardHeader title={t('antennaAlignment.passes.satellitesTitle')} />
        <CardBody>
          <div className="alignment-scroll">
            <table className="alignment-table" data-testid="passes-satellites">
              <caption className="visually-hidden">{t('antennaAlignment.passes.satellitesTitle')}</caption>
              <thead>
                <tr>
                  <th scope="col">{t('antennaAlignment.passes.columns.satellite')}</th>
                  <th scope="col">{t('antennaAlignment.passes.columns.status')}</th>
                  <th scope="col">{t('antennaAlignment.passes.columns.dataAge')}</th>
                </tr>
              </thead>
              <tbody>
                {data.satellites.map((item) => (
                  <tr key={item.id} data-testid={`passes-satellite-${item.id}`}>
                    <td>{item.name}</td>
                    <td>{t(`antennaAlignment.passes.status.${item.status}` as TranslationKey, { count: item.passCount })}</td>
                    <td>
                      {item.elements === null ? (
                        t('antennaAlignment.passes.noElementsAge')
                      ) : item.elements.ageState === 'warning' ? (
                        <StateBadge
                          state="Warning"
                          reason={t('antennaAlignment.passes.ageOld', {
                            age: orbitText.age(item.elements.ageSeconds),
                            days: item.elements.warnAfterDays,
                          })}
                        />
                      ) : (
                        t('antennaAlignment.passes.age', { age: orbitText.age(item.elements.ageSeconds) })
                      )}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
        </CardBody>
      </Card>

      <Card>
        <CardHeader title={t('antennaAlignment.passes.tableTitle')} />
        <CardBody>
          {data.passes.length === 0 ? (
            <EmptyState icon={CalendarX2} title={t('antennaAlignment.passes.emptyTitle')}>
              {t('antennaAlignment.passes.emptyText')}
            </EmptyState>
          ) : (
            <div className="alignment-scroll">
              <table className="alignment-table" data-testid="passes-table">
                <caption className="visually-hidden">{t('antennaAlignment.passes.tableTitle')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('antennaAlignment.passes.columns.satellite')}</th>
                    <th scope="col">{t('antennaAlignment.passes.columns.rise')}</th>
                    <th scope="col">{t('antennaAlignment.passes.columns.maxElevation')}</th>
                    <th scope="col">{t('antennaAlignment.passes.columns.duration')}</th>
                    <th scope="col">{t('antennaAlignment.passes.columns.azimuths')}</th>
                    <th scope="col">{t('antennaAlignment.passes.columns.direction')}</th>
                    <th scope="col">
                      <span className="visually-hidden">{t('antennaAlignment.passes.columns.show')}</span>
                    </th>
                  </tr>
                </thead>
                <tbody>
                  {data.passes.map((item, index) => {
                    const name = nameOf(item.satelliteId);
                    const shown = item === pass;
                    return (
                      <tr key={`${item.satelliteId}-${item.rise.time}`} data-testid={`passes-row-${String(index)}`}>
                        <td>{name}</td>
                        <td>
                          {local(item.rise.time)}
                          {item.startsBeforeWindow && <span className="field-note"> {t('antennaAlignment.passes.alreadyUp')}</span>}
                        </td>
                        <td>{degrees(item.maxElevationDeg, 1)}</td>
                        <td>{duration(item.durationSeconds)}</td>
                        <td>{t('antennaAlignment.passes.azimuthRange', { rise: degrees(item.rise.azimuthDeg), set: degrees(item.set.azimuthDeg) })}</td>
                        <td>{t(`antennaAlignment.passes.direction.${item.direction}` as TranslationKey)}</td>
                        <td>
                          <Button
                            size="small"
                            variant={shown ? 'primary' : 'secondary'}
                            aria-pressed={shown}
                            aria-label={t('antennaAlignment.passes.showLabel', { name, time: local(item.rise.time) })}
                            onClick={() => {
                              onSelect(index);
                            }}
                          >
                            {t('antennaAlignment.passes.show')}
                          </Button>
                        </td>
                      </tr>
                    );
                  })}
                </tbody>
              </table>
            </div>
          )}
        </CardBody>
      </Card>

      {pass !== undefined && (
        <Card>
          <CardHeader
            title={t('antennaAlignment.passes.plotTitle', { name: nameOf(pass.satelliteId), time: local(pass.rise.time) })}
            actions={<Badge tone="info">{t('antennaAlignment.passes.estimate')}</Badge>}
          />
          <CardBody>
            <div className="passes-detail">
              <PassSkyPlot pass={pass} satelliteName={nameOf(pass.satelliteId)} mask={data.horizonMask} />
              <dl className="passes-facts" data-testid="passes-facts">
                {(['rise', 'culmination', 'set'] as const).map((key) => (
                  <div key={key}>
                    <dt>{t(`antennaAlignment.passes.facts.${key}` as TranslationKey)}</dt>
                    <dd>
                      {t('antennaAlignment.passes.facts.point', {
                        time: local(pass[key].time),
                        azimuth: degrees(pass[key].azimuthDeg),
                        elevation: degrees(pass[key].elevationDeg, 1),
                      })}
                      {pass[key].dopplerHz !== null && (
                        <>
                          {' · '}
                          {t('antennaAlignment.passes.facts.doppler', {
                            value: formatNumber(pass[key].dopplerHz, { maximumFractionDigits: 0, signDisplay: 'exceptZero' }),
                          })}
                        </>
                      )}
                    </dd>
                  </div>
                ))}
                <div>
                  <dt>{t('antennaAlignment.passes.columns.duration')}</dt>
                  <dd>{duration(pass.durationSeconds)}</dd>
                </div>
                <div>
                  <dt>{t('antennaAlignment.passes.columns.direction')}</dt>
                  <dd>{t(`antennaAlignment.passes.direction.${pass.direction}` as TranslationKey)}</dd>
                </div>
              </dl>
            </div>
          </CardBody>
        </Card>
      )}
    </>
  );
}

/** The answer of the API that stops the page: translated by code, with a link to the tab where it is fixed. */
function PassesFailure({ error, onOpenTab }: { readonly error: unknown; readonly onOpenTab: ((tab: PassesTab) => void) | undefined }) {
  const i18n = useI18n();
  const { t } = i18n;
  const presented = presentApiError(error, i18n);
  const tab = isApiClientError(error) ? passesTabForError(error.code) : null;
  const blocked = isApiClientError(error) && error.errorClass === 'conflict';
  return (
    <Alert tone={blocked ? 'attention' : 'error'} title={t('antennaAlignment.passes.failedTitle')}>
      <p className="error-block-message" data-testid="passes-failure">
        {presented.message}
      </p>
      {presented.requestId !== null && <p className="error-block-request">{t('errorBlock.requestId', { id: presented.requestId })}</p>}
      {tab !== null && onOpenTab !== undefined && (
        <Button
          size="small"
          onClick={() => {
            onOpenTab(tab);
          }}
        >
          {t(`antennaAlignment.pointing.openTab.${tab}` as TranslationKey)}
        </Button>
      )}
    </Alert>
  );
}
