// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { OrbitalElements, OrbitalOverview, OrbitalPosition } from '../../api/types';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { Input } from '../../components/Input';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useCommand } from '../spectrum/useCommand';
import { useOrbitText } from './OrbitReports';
import { humanAge, utcTimeOf } from './orbitModel';

export type OrbitSatellitesApi = Pick<ApiClient, 'deleteOrbital' | 'getOrbitalPosition'>;

interface Props {
  readonly api: OrbitSatellitesApi;
  readonly overview: OrbitalOverview;
  /** Runs after elements were deleted: the list is read again. */
  readonly onChanged: () => void;
}

/** The tracked satellites with the elements stored for each, and the stored sets nobody tracks any more. */
export function OrbitSatellites({ api, overview, onChanged }: Props) {
  const { t } = useI18n();
  const [timeText, setTimeText] = useState('');
  const time = utcTimeOf(timeText);
  const timeProblem = time === null ? t('antennaAlignment.orbit.satellites.timeInvalid') : undefined;
  const at = time ?? undefined;
  return (
    <Card>
      <CardHeader title={t('antennaAlignment.orbit.satellites.title')} />
      <CardBody>
        <p>{t('antennaAlignment.orbit.satellites.intro')}</p>
        <div className="orbit-time">
          <Field
            label={t('antennaAlignment.orbit.satellites.timeLabel')}
            help={t('antennaAlignment.orbit.satellites.timeHelp')}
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
                  setTimeText(event.target.value);
                }}
              />
            )}
          </Field>
        </div>
        {overview.satellites.length === 0 ? (
          <p className="field-note">{t('antennaAlignment.orbit.satellites.empty')}</p>
        ) : (
          <ul aria-label={t('antennaAlignment.orbit.satellites.listLabel')} className="satellite-list">
            {overview.satellites.map((satellite) => (
              <li key={satellite.id} data-testid={`orbit-satellite-${satellite.id}`}>
                <h3>
                  {satellite.name}{' '}
                  <Badge tone={satellite.kind === 'builtin' ? 'info' : 'attention'}>
                    {t(`antennaAlignment.orbit.satellites.kinds.${satellite.kind}` as TranslationKey)}
                  </Badge>
                </h3>
                <dl>
                  <dt>{t('antennaAlignment.orbit.satellites.orbit')}</dt>
                  <dd>{t(`antennaAlignment.orbit.satellites.orbits.${satellite.orbit}` as TranslationKey)}</dd>
                  <dt>{t('antennaAlignment.orbit.satellites.noradId')}</dt>
                  <dd>{satellite.noradId === null ? t('antennaAlignment.orbit.satellites.noradNone') : String(satellite.noradId)}</dd>
                </dl>
                {satellite.elements === null ? (
                  <>
                    <p>
                      <strong>{t('antennaAlignment.orbit.satellites.noElements')}</strong>
                    </p>
                    <p className="field-note">{t('antennaAlignment.orbit.satellites.noElementsHelp')}</p>
                  </>
                ) : (
                  <ElementsView
                    api={api}
                    elements={satellite.elements}
                    name={satellite.name}
                    at={at}
                    timeValid={time !== null}
                    onChanged={onChanged}
                  />
                )}
              </li>
            ))}
          </ul>
        )}
        {overview.other.length > 0 && (
          <section aria-labelledby="orbit-other-title" className="orbit-block">
            <h3 id="orbit-other-title" className="orbit-subheading">
              {t('antennaAlignment.orbit.satellites.otherTitle')}
            </h3>
            <p className="field-note">{t('antennaAlignment.orbit.satellites.otherText')}</p>
            <ul aria-labelledby="orbit-other-title" className="satellite-list">
              {overview.other.map((elements) => {
                const name =
                  elements.name ?? t('antennaAlignment.orbit.satellites.otherName', { norad: String(elements.noradId) });
                return (
                  <li key={elements.noradId} data-testid={`orbit-other-${String(elements.noradId)}`}>
                    <h4>{name}</h4>
                    <ElementsView
                      api={api}
                      elements={elements}
                      name={name}
                      at={at}
                      timeValid={time !== null}
                      onChanged={onChanged}
                    />
                  </li>
                );
              })}
            </ul>
          </section>
        )}
      </CardBody>
    </Card>
  );
}

interface ElementsViewProps {
  readonly api: OrbitSatellitesApi;
  readonly elements: OrbitalElements;
  /** The name the actions and the confirmation use. */
  readonly name: string;
  /** The time asked for, or `undefined` for now. */
  readonly at: string | undefined;
  readonly timeValid: boolean;
  readonly onChanged: () => void;
}

/** The stored elements of one satellite: epoch, age, origin, values, original text, and the actions on them. */
function ElementsView({ api, elements, name, at, timeValid, onChanged }: ElementsViewProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const text = useOrbitText();
  const [position, setPosition] = useState<OrbitalPosition | null>(null);
  const [confirming, setConfirming] = useState(false);
  const calculate = useCommand((time: string | undefined) => api.getOrbitalPosition(elements.noradId, time));
  const remove = useCommand(() => api.deleteOrbital(elements.noradId));
  const removal = remove.error === null ? null : presentApiError(remove.error, i18n);
  const failure = calculate.error === null ? null : presentApiError(calculate.error, i18n);
  const number = (value: number | null, digits: number) =>
    value === null ? null : formatNumber(value, { maximumFractionDigits: digits });
  const inclination = number(elements.inclinationDeg, 4);
  const eccentricity = number(elements.eccentricity, 7);
  const meanMotion = number(elements.meanMotionRevPerDay, 8);

  return (
    <div className="orbit-elements" data-testid={`orbit-elements-${String(elements.noradId)}`}>
      {!elements.valid && (
        <StateBadge
          state="Error"
          reason={t('antennaAlignment.orbit.elements.invalidReason', {
            reason: text.message(elements.problem ?? '', elements.problem ?? ''),
          })}
        />
      )}
      <dl className="orbit-facts">
        {elements.valid && elements.epoch !== null && (
          <>
            <dt>{t('antennaAlignment.orbit.elements.epoch')}</dt>
            <dd>{text.time(elements.epoch)}</dd>
          </>
        )}
        {elements.valid && elements.ageSeconds !== null && (
          <>
            <dt>{t('antennaAlignment.orbit.elements.age')}</dt>
            <dd data-testid={`orbit-age-${String(elements.noradId)}`}>
              <span>{text.age(elements.ageSeconds)}</span> <AgeFlag state={elements.ageState} days={elements.warnAfterDays} />
            </dd>
          </>
        )}
        <dt>{t('antennaAlignment.orbit.elements.source')}</dt>
        <dd>{text.source(elements.source)}</dd>
        <dt>{t('antennaAlignment.orbit.elements.fetched')}</dt>
        <dd>
          {text.time(elements.fetchedAt)} ({text.age(elements.fetchedAgeSeconds)})
        </dd>
        <dt>{t('antennaAlignment.orbit.elements.format')}</dt>
        <dd>{t(`antennaAlignment.orbit.source.formats.${elements.format}` as TranslationKey)}</dd>
        {elements.geosynchronous !== null && (
          <>
            <dt>{t('antennaAlignment.orbit.elements.geosynchronous')}</dt>
            <dd>{t(elements.geosynchronous ? 'antennaAlignment.orbit.elements.yes' : 'antennaAlignment.orbit.elements.no')}</dd>
          </>
        )}
        {inclination !== null && (
          <>
            <dt>{t('antennaAlignment.orbit.elements.inclination')}</dt>
            <dd>{t('antennaAlignment.orbit.elements.degrees', { value: inclination })}</dd>
          </>
        )}
        {eccentricity !== null && (
          <>
            <dt>{t('antennaAlignment.orbit.elements.eccentricity')}</dt>
            <dd>{eccentricity}</dd>
          </>
        )}
        {meanMotion !== null && (
          <>
            <dt>{t('antennaAlignment.orbit.elements.meanMotion')}</dt>
            <dd>{t('antennaAlignment.orbit.elements.revPerDay', { value: meanMotion })}</dd>
          </>
        )}
      </dl>
      <details className="orbit-raw">
        <summary>{t('antennaAlignment.orbit.elements.raw')}</summary>
        <pre tabIndex={0} role="region" aria-label={t('antennaAlignment.orbit.elements.raw')}>
          {elements.raw}
        </pre>
      </details>
      <div className="form-actions">
        {elements.valid && (
          <Button
            variant="primary"
            disabled={calculate.pending || !timeValid}
            aria-label={t('antennaAlignment.orbit.position.buttonLabel', { name })}
            onClick={() => {
              setPosition(null);
              void calculate.run(at).then((answer) => {
                if (answer !== null) setPosition(answer);
              });
            }}
          >
            {calculate.pending ? t('antennaAlignment.orbit.position.calculating') : t('antennaAlignment.orbit.position.button')}
          </Button>
        )}
        <Can permission="satellites.manage">
        <Button
          variant="danger"
          disabled={remove.pending}
          aria-label={t('antennaAlignment.orbit.delete.label', { name })}
          onClick={() => {
            setConfirming(true);
          }}
        >
          {t('antennaAlignment.orbit.delete.button')}
        </Button>
        </Can>
      </div>
      {failure !== null && (
        <Alert tone="error" title={t('antennaAlignment.orbit.position.failedTitle')}>
          {failure.message}
        </Alert>
      )}
      {removal !== null && (
        <Alert tone="error" title={t('antennaAlignment.orbit.delete.failedTitle')}>
          {removal.message}
        </Alert>
      )}
      {position !== null && <PositionView position={position} />}
      <ConfirmDialog
        open={confirming}
        tone="danger"
        title={t('antennaAlignment.orbit.delete.title')}
        message={<p>{t('antennaAlignment.orbit.delete.text', { name, norad: String(elements.noradId) })}</p>}
        confirmLabel={t('antennaAlignment.orbit.delete.button')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setConfirming(false);
        }}
        onConfirm={() => {
          setConfirming(false);
          void remove.run().then((answer) => {
            if (answer !== null) onChanged();
          });
        }}
      />
    </div>
  );
}

/** The age flag of a set: fresh, or the standard Warning state with its reason. */
function AgeFlag({ state, days }: { readonly state: 'fresh' | 'warning' | null; readonly days: number }) {
  const { t } = useI18n();
  if (state === 'warning') {
    return <StateBadge state="Warning" reason={t('antennaAlignment.orbit.elements.oldReason', { days })} />;
  }
  if (state === 'fresh') return <Badge tone="success">{t('antennaAlignment.orbit.elements.fresh')}</Badge>;
  return null;
}

/** A position calculated from the elements: always with the epoch, the offset from it and the age flag. */
function PositionView({ position }: { readonly position: OrbitalPosition }) {
  const { t, formatNumber } = useI18n();
  const text = useOrbitText();
  const km = (value: number) => formatNumber(value, { maximumFractionDigits: 1 });
  const degrees = (value: number) => t('antennaAlignment.orbit.elements.degrees', { value: formatNumber(value, { maximumFractionDigits: 4 }) });
  const seconds = Math.abs(position.offsetSeconds);
  const offset =
    humanAge(seconds).unit === 'underMinute'
      ? t('antennaAlignment.orbit.position.atEpoch')
      : t(position.offsetSeconds < 0 ? 'antennaAlignment.orbit.position.before' : 'antennaAlignment.orbit.position.after', {
          age: text.age(seconds),
        });
  return (
    <section className="orbit-position" aria-label={t('antennaAlignment.orbit.position.title')} data-testid="orbit-position">
      <h4 className="orbit-subheading">{t('antennaAlignment.orbit.position.title')}</h4>
      {position.ageState === 'warning' && (
        <Alert tone="attention">{t('antennaAlignment.orbit.position.warningText', { days: position.warnAfterDays })}</Alert>
      )}
      <dl className="orbit-facts">
        <dt>{t('antennaAlignment.orbit.position.time')}</dt>
        <dd>{text.time(position.time)}</dd>
        <dt>{t('antennaAlignment.orbit.position.latitude')}</dt>
        <dd>{degrees(position.latitudeDeg)}</dd>
        <dt>{t('antennaAlignment.orbit.position.longitude')}</dt>
        <dd>{degrees(position.longitudeDeg)}</dd>
        <dt>{t('antennaAlignment.orbit.position.altitude')}</dt>
        <dd>{t('antennaAlignment.orbit.position.km', { value: km(position.altitudeKm) })}</dd>
        <dt>{t('antennaAlignment.orbit.position.ecef')}</dt>
        <dd>
          {t('antennaAlignment.orbit.position.ecefValue', {
            x: km(position.ecef.xKm),
            y: km(position.ecef.yKm),
            z: km(position.ecef.zKm),
          })}
        </dd>
        <dt>{t('antennaAlignment.orbit.position.epoch')}</dt>
        <dd>{text.time(position.epoch)}</dd>
        <dt>{t('antennaAlignment.orbit.position.offset')}</dt>
        <dd data-testid="orbit-position-offset">{offset}</dd>
        <dt>{t('antennaAlignment.orbit.position.ageFlag')}</dt>
        <dd>
          <AgeFlag state={position.ageState} days={position.warnAfterDays} />
        </dd>
      </dl>
      <p className="field-note">
        {t('antennaAlignment.orbit.position.origin', { source: text.source(position.source), fetched: text.time(position.fetchedAt) })}
      </p>
      <p className="field-note">{t('antennaAlignment.orbit.position.note')}</p>
    </section>
  );
}
