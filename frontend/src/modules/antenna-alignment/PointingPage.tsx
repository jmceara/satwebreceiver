// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { OrbitalOverview, Pointing, SatelliteProfileView } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Compass } from '../../components/Compass';
import { ElevationGauge } from '../../components/ElevationGauge';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { SkewIndicator } from '../../components/SkewIndicator';
import { StateBadge } from '../../components/StateBadge';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { utcTimeOf } from './orbitModel';
import { POLL_MS, firstFrequencyHz, pointingQuery, tabForError, toleranceOf, type PointingTab, type Tolerance } from './pointingModel';
import { PointingSummary } from './PointingSummary';
import { usePointingText, type PointingRow, type PointingTexts } from './pointingText';
import { readPointing } from './satelliteModel';

export type PointingApi = Pick<ApiClient, 'getConfig' | 'getOrbital' | 'getSatellites' | 'getPointing'>;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

interface PageProps {
  readonly api: PointingApi;
  /** Opens another tab of the module (the Station, Satellite or Orbit tab) when the answer says something must be set there. */
  readonly onOpenTab?: ((tab: PointingTab) => void) | undefined;
  /** The satellite to show first (the alignment assistant's choice); the saved target when absent. */
  readonly satellite?: string | undefined;
}

/** The Pointing page: where to point the registered antenna at a satellite, drawn and written (task 113). */
export function PointingPage({ api, onOpenTab, satellite }: PageProps) {
  const loadConfig = useCallback((signal: AbortSignal) => api.getConfig({ signal }), [api]);
  const loadOverview = useCallback((signal: AbortSignal) => api.getOrbital({ signal }), [api]);
  const loadProfiles = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const config = useRequest(loadConfig);
  const overview = useRequest(loadOverview);
  const profiles = useRequest(loadProfiles);
  if (config.data === null) {
    return config.status === 'error' ? <ErrorBlock error={config.error} onRetry={config.reload} /> : <LoadingIndicator />;
  }
  if (overview.data === null) {
    return overview.status === 'error' ? (
      <ErrorBlock error={overview.error} onRetry={overview.reload} />
    ) : (
      <LoadingIndicator />
    );
  }
  // The profiles only give the frequency of the beamwidth estimate: without them the page works and says there is no estimate.
  if (profiles.data === null && profiles.status === 'loading') return <LoadingIndicator />;
  const antenna = isRecord(config.data.settings.antenna) ? config.data.settings.antenna : {};
  return (
    <PointingView
      api={api}
      section={antenna}
      overview={overview.data}
      profiles={profiles.data?.profiles ?? []}
      onOpenTab={onOpenTab}
      initial={satellite}
    />
  );
}

interface ViewProps {
  readonly api: PointingApi;
  /** The `antenna` section as stored; only the target and the antenna are read from it, never the station. */
  readonly section: Record<string, unknown>;
  readonly overview: OrbitalOverview;
  readonly profiles: readonly SatelliteProfileView[];
  readonly onOpenTab: ((tab: PointingTab) => void) | undefined;
  readonly initial: string | undefined;
}

function PointingView({ api, section, overview, profiles, onOpenTab, initial }: ViewProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const target = readPointing(section.pointing).target;
  const [viewing, setViewing] = useState(initial ?? target ?? '');
  const [timeText, setTimeText] = useState('');
  // The last valid time: a half-typed time does not send a request.
  const [appliedAt, setAppliedAt] = useState<string | undefined>(undefined);
  const [auto, setAuto] = useState(false);
  const [summaryOpen, setSummaryOpen] = useState(false);

  const load = useCallback(
    (signal: AbortSignal) => api.getPointing(pointingQuery(viewing, appliedAt), { signal }),
    [api, viewing, appliedAt],
  );
  const request = useRequest(load);
  const { reload } = request;

  // "Update every 10 seconds": off by default, stopped when the page is left (the effect is cleaned up) and
  // paused while the document is hidden.
  useEffect(() => {
    if (!auto) return undefined;
    const timer = setInterval(() => {
      if (document.visibilityState !== 'hidden') reload();
    }, POLL_MS);
    return () => {
      clearInterval(timer);
    };
  }, [auto, reload]);

  const data: Pointing | null = request.status === 'error' ? null : request.data;
  const texts = usePointingText();
  const tolerance = data === null ? null : toleranceOf(section.antenna, firstFrequencyHz(profiles, data.satellite.id));
  const built = data === null || tolerance === null ? null : texts.build(data, tolerance);

  const timeProblem = utcTimeOf(timeText) === null ? t('antennaAlignment.pointing.timeInvalid') : undefined;
  const satellites = overview.satellites;
  const listed = satellites.some((satellite) => satellite.id === viewing);
  const targetName = satellites.find((satellite) => satellite.id === target)?.name ?? target;
  const otherThanTarget = viewing !== '' && viewing !== target;

  return (
    <div className="pointing-page">
      <Card>
        <CardHeader
          title={t('antennaAlignment.pointing.title')}
          actions={
            <>
              <Button variant="primary" disabled={request.status === 'loading'} onClick={reload}>
                {request.status === 'loading' ? t('antennaAlignment.pointing.refreshing') : t('antennaAlignment.pointing.refresh')}
              </Button>
              <Button
                variant="secondary"
                disabled={built === null}
                onClick={() => {
                  setSummaryOpen(true);
                }}
              >
                {t('antennaAlignment.pointing.summary.open')}
              </Button>
            </>
          }
        />
        <CardBody>
          <p>{t('antennaAlignment.pointing.intro')}</p>
          <div className="pointing-controls">
            <Field label={t('antennaAlignment.pointing.satelliteLabel')} help={t('antennaAlignment.pointing.satelliteHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={viewing}
                  onChange={(event) => {
                    setViewing(event.target.value);
                  }}
                >
                  {viewing === '' && <option value="">{t('antennaAlignment.pointing.satelliteNone')}</option>}
                  {viewing !== '' && !listed && <option value={viewing}>{viewing}</option>}
                  {satellites.map((satellite) => (
                    <option key={satellite.id} value={satellite.id}>
                      {satellite.name}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field
              label={t('antennaAlignment.pointing.timeLabel')}
              help={t('antennaAlignment.pointing.timeHelp')}
              error={timeProblem}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="text"
                  autoComplete="off"
                  spellCheck={false}
                  value={timeText}
                  onChange={(event) => {
                    const text = event.target.value;
                    setTimeText(text);
                    const parsed = utcTimeOf(text);
                    if (parsed !== null) setAppliedAt(parsed);
                  }}
                />
              )}
            </Field>
          </div>
          {otherThanTarget && (
            <p className="field-note" data-testid="pointing-viewing-only">
              {targetName === null
                ? t('antennaAlignment.pointing.viewingOnlyNoTarget')
                : t('antennaAlignment.pointing.viewingOnly', { target: targetName })}
            </p>
          )}
          <Switch
            label={t('antennaAlignment.pointing.autoLabel')}
            help={t('antennaAlignment.pointing.autoHelp')}
            checked={auto}
            onChange={(event) => {
              setAuto(event.target.checked);
            }}
          />
        </CardBody>
      </Card>

      {request.status === 'error' && <PointingFailure error={request.error} onOpenTab={onOpenTab} />}
      {request.status === 'loading' && data === null && <LoadingIndicator />}
      {data !== null && built !== null && tolerance !== null && (
        <div className="pointing-result" aria-busy={request.status === 'loading'} data-testid="pointing-result">
          <Results data={data} tolerance={tolerance} texts={built} />
        </div>
      )}
      {built !== null && (
        <PointingSummary
          open={summaryOpen}
          onClose={() => {
            setSummaryOpen(false);
          }}
          texts={built}
        />
      )}
    </div>
  );
}

/** The answer of the API that stops the page: translated by code, with a link to the tab where it is fixed. */
export function PointingFailure({ error, onOpenTab }: { readonly error: unknown; readonly onOpenTab: ((tab: PointingTab) => void) | undefined }) {
  const i18n = useI18n();
  const { t } = i18n;
  const presented = presentApiError(error, i18n);
  const tab = isApiClientError(error) ? tabForError(error.code) : null;
  const blocked = isApiClientError(error) && error.errorClass === 'conflict';
  return (
    <Alert tone={blocked ? 'attention' : 'error'} title={t('antennaAlignment.pointing.failedTitle')}>
      <p className="error-block-message" data-testid="pointing-failure">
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

function Facts({ rows }: { readonly rows: readonly PointingRow[] }) {
  return (
    <dl className="pointing-facts">
      {rows.map((row) => (
        <div key={row.id} className="pointing-fact" data-testid={`pointing-row-${row.id}`}>
          <dt>{row.label}</dt>
          <dd>{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

interface ResultsProps {
  readonly data: Pointing;
  readonly tolerance: Tolerance;
  readonly texts: PointingTexts;
}

function Results({ data, tolerance, texts }: ResultsProps) {
  const { t } = useI18n();
  const band = tolerance.ok ? tolerance.halfDeg : null;
  const elements = data.position.elements;
  return (
    <>
      {texts.warnings.length > 0 && (
        <ul className="pointing-warnings" aria-label={t('antennaAlignment.pointing.warnings.label')} data-testid="pointing-warnings">
          {texts.warnings.map((warning) => (
            <li key={warning}>
              <StateBadge state="Warning" reason={warning} />
            </li>
          ))}
        </ul>
      )}

      <Card>
        <CardHeader title={t('antennaAlignment.pointing.indicators')} subtitle={t('antennaAlignment.pointing.calculatedNote')} />
        <CardBody>
          <div className="pointing-indicators">
            <section aria-labelledby="pointing-compass-title" className="pointing-indicator">
              <h3 id="pointing-compass-title" className="pointing-subheading">
                {t('antennaAlignment.pointing.azimuthTitle')}
              </h3>
              <Compass trueDeg={data.azimuth.trueDeg} magneticDeg={data.azimuth.magneticDeg} toleranceDeg={band} />
              {!data.azimuth.defined && <p className="indicator-note">{t('antennaAlignment.pointing.azimuth.undefined')}</p>}
              {!tolerance.ok && (
                <p className="indicator-note" data-testid="pointing-no-band">
                  {t(tolerance.reason === 'noDish' ? 'antennaAlignment.pointing.tolerance.noDish' : 'antennaAlignment.pointing.tolerance.noFrequency')}
                </p>
              )}
            </section>
            <section aria-labelledby="pointing-elevation-title" className="pointing-indicator">
              <h3 id="pointing-elevation-title" className="pointing-subheading">
                {t('antennaAlignment.pointing.elevationTitle')}
              </h3>
              <ElevationGauge
                elevationDeg={data.elevation.usedDeg}
                maskDeg={data.visibility.maskDeg}
                thresholdDeg={data.visibility.lowElevationThresholdDeg}
                toleranceDeg={band}
              />
            </section>
            <section aria-labelledby="pointing-skew-title" className="pointing-indicator">
              <h3 id="pointing-skew-title" className="pointing-subheading">
                {t('antennaAlignment.pointing.skewTitle')}
              </h3>
              <SkewIndicator state={data.skew.state} reason={data.skew.reason} deg={data.skew.deg} polarization={data.skew.polarization} />
            </section>
          </div>
          {tolerance.ok && <p className="field-note">{t('antennaAlignment.pointing.tolerance.note')}</p>}
        </CardBody>
      </Card>

      <Card>
        <CardHeader title={t('antennaAlignment.pointing.readouts')} />
        <CardBody>
          <Facts rows={texts.header} />
          <Facts rows={texts.angles} />
          <Facts rows={texts.tolerance} />
          {data.azimuth.defined && data.azimuth.magneticDeg !== null && (
            <p className="field-note">{t('antennaAlignment.pointing.azimuth.magneticRule')}</p>
          )}
          {data.magneticDeclination === null && (
            <p className="field-note" data-testid="pointing-declination-help">
              {t('antennaAlignment.pointing.declination.help')}
            </p>
          )}
        </CardBody>
      </Card>

      <Card>
        <CardHeader title={t('antennaAlignment.pointing.positionTitle')} />
        <CardBody>
          <Facts rows={texts.position} />
          {elements !== null && (
            <p>
              {elements.ageState === 'warning' ? (
                <StateBadge state="Warning" reason={t('antennaAlignment.pointing.age.old', { days: elements.warnAfterDays })} />
              ) : (
                <Badge tone="success">{t('antennaAlignment.pointing.age.freshBadge')}</Badge>
              )}
            </p>
          )}
          {texts.notes.map((note) => (
            <p key={note} className="field-note">
              {note}
            </p>
          ))}
        </CardBody>
      </Card>
    </>
  );
}
