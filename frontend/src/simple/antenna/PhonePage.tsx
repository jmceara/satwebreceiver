// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useRef, useState, type ReactNode } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';

import { useI18n } from '../../i18n/useI18n';
import { browserOrientationSource } from '../../modules/antenna-alignment/phoneSources';
import { useOrientation } from '../../modules/antenna-alignment/useOrientation';
import { browserWakeRequest, useWakeLock } from '../../modules/antenna-alignment/useWakeLock';
import { usePageVisible } from '../../modules/spectrum/useSpectrumStream';
import { usePhoneAddress } from '../../shared/phoneAddress';
import { SimpleIcon, type SimpleIconName } from '../icons';
import { FIRST_RUN_QUERY, SIMPLE_ALIGN, SIMPLE_ANTENNA, SIMPLE_FIRST_PICTURE, SIMPLE_PHONE } from '../place';
import { usePlaceText } from '../settings/texts';
import { useStation } from '../useStation';
import { aimOf, bearing, compassPoint, heightWord, isRight, type PhoneReading, type Target } from './aim';
import { CompassDial, RestFigure, TiltDrawing } from './drawings';
import { LEVEL_LOOK, MISSING_LOOK, NorthNote } from './pieces';
import { useLevel } from './useLevel';
import { useTarget, type AntennaTarget } from './useTarget';

/** Between two words to the station that this phone is here. */
const HERE_INTERVAL_MS = 4_000;
const STEPS = ['turn', 'lift', 'signal'] as const;
type Step = (typeof STEPS)[number];

function useSayHere() {
  const { api } = useStation().services;
  const visible = usePageVisible();
  useEffect(() => {
    if (!visible) return undefined;
    const controller = new AbortController();
    const say = () => {
      // The page on the computer only misses its note when this fails.
      api.sayPhoneIsAligning({ signal: controller.signal }).catch(() => undefined);
    };
    say();
    const timer = setInterval(say, HERE_INTERVAL_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [api, visible]);
}

/**
 * The phone at the antenna (task 441): direction, height and signal, one after the other. Only the person goes to the next step,
 * with a button; the readings of the sensors change the words and never the step.
 */
export function PhonePage() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [query] = useSearchParams();
  const first = query.has(FIRST_RUN_QUERY);
  const request = useTarget();
  const [step, setStep] = useState<Step>('turn');
  const [source] = useState(browserOrientationSource);
  const [wake] = useState(browserWakeRequest);
  const sensors = useOrientation(source, 'top');
  const [blocked, setBlocked] = useState(false);
  useWakeLock(wake);
  useSayHere();
  const address = usePhoneAddress(useStation().services.api);

  const frame = {
    step,
    onClose: () => void navigate(first ? `${SIMPLE_ALIGN}?${FIRST_RUN_QUERY}=1` : SIMPLE_ALIGN),
  };
  const { data } = request;
  if (data === null)
    return (
      <PhoneFrame {...frame} view="loading" footer={null}>
        <h1 className="sm-big sm-small" tabIndex={-1}>
          {t(request.status === 'error' ? 'simpleApp.align.noAnswer' : 'simpleApp.loading')}
        </h1>
        {request.status === 'error' && (
          <button type="button" className="sm-btn" onClick={request.reload}>
            {t('simpleApp.tryAgain')}
          </button>
        )}
      </PhoneFrame>
    );
  const { target } = data;
  if (target === null) {
    const missing = MISSING_LOOK[data.missing ?? 'place'];
    return (
      <PhoneFrame
        {...frame}
        view="noPlace"
        footer={
          <Link className="sm-btn sm-primary" to={missing.to} state={missing.state}>
            {t(`simpleApp.align.${missing.action}`)}
          </Link>
        }
      >
        <Warning icon="pin" title={t(`simpleApp.align.${missing.title}`)} />
        <p className="sm-say">{t(`simpleApp.align.${missing.text}`)}</p>
      </PhoneFrame>
    );
  }

  if (step === 'signal')
    return (
      <SignalStep
        {...frame}
        onBack={() => {
          setStep('lift');
        }}
        onDone={() => void navigate(first ? SIMPLE_FIRST_PICTURE : SIMPLE_ANTENNA)}
      />
    );

  const toSignal = () => {
    setStep('signal');
  };
  const begin = () => {
    if (source === null || !source.secureContext || !source.available) setBlocked(true);
    else void sensors.start();
  };
  const { status, reading } = sensors;
  const without = blocked || status === 'denied' || status === 'noData' || (status === 'live' && reading?.absolute === false);
  if (without) {
    const why = blocked && source?.secureContext === false ? 'insecure' : status === 'denied' ? 'denied' : 'missing';
    const compassAt = why === 'insecure' && address.elsewhere ? `${address.origin}${SIMPLE_PHONE}${first ? `?${FIRST_RUN_QUERY}=1` : ''}` : null;
    return (
      <PhoneFrame
        {...frame}
        view="without"
        footer={
          <>
            {compassAt !== null && (
              <a className="sm-btn sm-primary" href={compassAt}>
                {t('simpleApp.align.sensors.useCompass')}
              </a>
            )}
            <button type="button" className={`sm-btn${compassAt === null ? ' sm-primary' : ''}`} onClick={toSignal}>
              {t('simpleApp.align.seeSignal')}
            </button>
          </>
        }
      >
        <Warning icon="warning" title={t(`simpleApp.align.sensors.${why}`)} />
        {why === 'insecure' && <p className="sm-say sm-https">{t('simpleApp.align.sensors.insecureText')}</p>}
        {compassAt !== null && <p className="sm-say">{t('simpleApp.align.sensors.useCompassText')}</p>}
        <p className="sm-say">
          {`${t('simpleApp.align.byHand.turn')} `}
          <b>{t(`simpleApp.align.point.${compassPoint(target.azimuth)}`)}</b>
          {` ${t('simpleApp.align.byHand.tilt')} `}
          <b>{t('simpleApp.align.byHand.degrees', { degrees: target.elevation })}</b>
          {` ${t('simpleApp.align.byHand.up', { height: t(`simpleApp.align.height.${heightWord(target.elevation)}`) })}`}
        </p>
        <p className="sm-muted sm-then">{t('simpleApp.align.byHand.then')}</p>
      </PhoneFrame>
    );
  }
  if (status === 'requesting' || status === 'waiting')
    return (
      <PhoneFrame {...frame} view="wait" footer={null}>
        <div className="sm-big">
          <SimpleIcon name="pin" />
          <h1 tabIndex={-1} className="sm-of-big">
            {t('simpleApp.align.sensors.reading')}
          </h1>
        </div>
        <p className="sm-say">{t('simpleApp.align.sensors.allow')}</p>
      </PhoneFrame>
    );
  if (status !== 'live' || reading === null || data.declination === null)
    return (
      <PhoneFrame
        {...frame}
        view="start"
        footer={
          data.declination === null ? (
            <button type="button" className="sm-btn" onClick={toSignal}>
              {t('simpleApp.align.seeSignal')}
            </button>
          ) : (
            <>
              <button type="button" className="sm-btn sm-primary" onClick={begin}>
                {t('simpleApp.align.start')}
              </button>
              <p className="sm-muted">{t('simpleApp.align.willAsk')}</p>
            </>
          )
        }
      >
        <RestFigure />
        <h1 className="sm-big sm-rest" tabIndex={-1}>
          {t('simpleApp.align.restTitle')}
        </h1>
        {data.declination === null ? <NorthNote onDone={request.reload} /> : <p className="sm-say">{t('simpleApp.align.restText')}</p>}
      </PhoneFrame>
    );
  return (
    <AimStep
      {...frame}
      data={data}
      target={target}
      declination={data.declination}
      compass={reading.headingDeg}
      tilt={reading.tiltDeg}
      step={step}
      onStep={setStep}
    />
  );
}

function Warning({ icon, title }: { readonly icon: SimpleIconName; readonly title: string }) {
  return (
    <div className="sm-big sm-warn">
      <SimpleIcon name={icon} />
      <h1 tabIndex={-1} className="sm-of-big">
        {title}
      </h1>
    </div>
  );
}

/** Always dark, read at arm's length outdoors. `view` names what is shown: a new one starts at its title. */
function PhoneFrame({
  step,
  view,
  onClose,
  footer,
  children,
}: {
  readonly step: Step;
  readonly view: string;
  readonly onClose: () => void;
  readonly footer: ReactNode;
  readonly children: ReactNode;
}) {
  const { t } = useI18n();
  const main = useRef<HTMLElement>(null);
  useEffect(() => {
    main.current?.querySelector('h1')?.focus({ preventScroll: true });
  }, [view]);
  const now = STEPS.indexOf(step);
  return (
    <div className="sm-phone">
      <header className="sm-hd">
        <button type="button" className="sm-icon-btn" aria-label={t('common.close')} onClick={onClose}>
          <SimpleIcon name="close" />
        </button>
        <div className="sm-phone-steps">
          {STEPS.map((name, index) => (
            <span key={name} aria-current={index === now ? 'step' : undefined}>
              {index < now && <SimpleIcon name="check" />}
              {`${index < now ? '' : String(index + 1)} ${t(`simpleApp.align.step.${name}`)}`}
            </span>
          ))}
        </div>
        <span className="sm-phone-gap" />
      </header>
      <main id="main-content" className="sm-phone-main" ref={main} tabIndex={-1}>
        {children}
      </main>
      <footer className="sm-phone-foot">{footer}</footer>
    </div>
  );
}

function AimStep({
  data,
  target,
  declination,
  compass,
  tilt,
  step,
  onStep,
  onClose,
}: {
  readonly data: AntennaTarget;
  readonly target: Target;
  readonly declination: number;
  /** `null` while the phone points straight up: the last direction stays. */
  readonly compass: number | null;
  readonly tilt: number;
  readonly step: Exclude<Step, 'signal'>;
  readonly onStep: (step: Step) => void;
  readonly onClose: () => void;
}) {
  const { t } = useI18n();
  const placeText = usePlaceText();
  const [last, setLast] = useState(compass ?? 0);
  if (compass !== null && compass !== last) setLast(compass);
  const reading: PhoneReading = { compass: compass ?? last, tilt };
  const { turn, lift } = aimOf(reading, declination, target);
  const [was, setWas] = useState({ turn: false, lift: false });
  const right = { turn: isRight('turn', turn, was.turn), lift: isRight('lift', lift, was.lift) };
  if (right.turn !== was.turn || right.lift !== was.lift) setWas(right);

  const up = step === 'lift';
  const done = right[step];
  const side = (value: number) => (value < 0 ? 'right' : 'left');
  const instruction: { readonly text: string; readonly icon: SimpleIconName } = done
    ? { text: t(up ? 'simpleApp.align.liftRight' : 'simpleApp.align.turnRight'), icon: 'checkCircle' }
    : up
      ? lift < 0
        ? { text: t('simpleApp.align.raise', { degrees: -lift }), icon: 'up' }
        : { text: t('simpleApp.align.lower', { degrees: lift }), icon: 'down' }
      : { text: t(`simpleApp.align.go.${side(turn)}`, { degrees: Math.abs(turn) }), icon: side(turn) };
  const advice = up
    ? !right.turn
      ? t(`simpleApp.align.moved.${side(turn)}`, { degrees: Math.abs(turn) })
      : t(done ? 'simpleApp.align.fixLift' : 'simpleApp.align.onlyLift')
    : t(done ? 'simpleApp.align.fixTurn' : 'simpleApp.align.bring');
  return (
    <PhoneFrame
      step={step}
      view={step}
      onClose={onClose}
      footer={
        <>
          <button
            type="button"
            className={`sm-btn${done ? ' sm-primary' : ''}`}
            onClick={() => {
              onStep(up ? 'signal' : 'lift');
            }}
          >
            {t(up ? 'simpleApp.align.toSignal' : 'simpleApp.align.toLift')}
          </button>
          {up && (
            <button
              type="button"
              className="sm-link"
              onClick={() => {
                onStep('turn');
              }}
            >
              {t('simpleApp.align.backToTurn')}
            </button>
          )}
        </>
      }
    >
      <div className={`sm-big ${done ? 'sm-ok' : 'sm-warn'}`}>
        <SimpleIcon name={instruction.icon} />
        <h1 tabIndex={-1} aria-live="polite">
          {instruction.text}
        </h1>
      </div>
      <div className={up ? 'sm-tilt' : 'sm-dial'}>
        {up ? (
          <TiltDrawing target={target} lift={lift} horizon={t('simpleApp.align.horizon')} top={t('simpleApp.align.topOfSky')} />
        ) : (
          <CompassDial target={target} turn={turn} right={right.turn} points={t('simpleApp.align.points')} />
        )}
      </div>
      <p className="sm-advice">{advice}</p>
      <p className="sm-readout">
        {t('simpleApp.align.readout.phone', { direction: bearing(target.azimuth + turn), height: target.elevation + lift })}{' '}
        {t('simpleApp.align.readout.satellite', { satellite: data.satellite, direction: target.azimuth, height: target.elevation })}
        <br />
        {t('simpleApp.align.readout.compass', { direction: bearing(reading.compass), correction: Math.round(declination) })}
        {data.place !== null && (
          <>
            <br />
            {t('simpleApp.align.readout.place', { place: placeText(data.place) })}
          </>
        )}
      </p>
    </PhoneFrame>
  );
}

/** Where the words of the best strength still fit beside the edge, percent. */
const BEST_FITS = { from: 24, to: 76 } as const;

function SignalStep({ step, onClose, onBack, onDone }: { readonly step: Step; readonly onClose: () => void; readonly onBack: () => void; readonly onDone: () => void }) {
  const { t } = useI18n();
  const { percent, corrections, word } = useLevel();
  const [best, setBest] = useState(0);
  if (percent > best) setBest(percent);
  const { tone, icon } = LEVEL_LOOK[word];
  const enough = word === 'good' || word === 'excellent';
  return (
    <PhoneFrame
      step={step}
      view="signal"
      onClose={onClose}
      footer={
        <>
          <button type="button" className={`sm-btn${enough ? ' sm-primary' : ''}`} onClick={onDone}>
            {t(enough ? 'simpleApp.align.finish' : 'simpleApp.align.finishAnyway')}
          </button>
          <button type="button" className="sm-link" onClick={onBack}>
            {t('simpleApp.align.backToLift')}
          </button>
        </>
      }
    >
      <div className={tone}>
        <h1 tabIndex={-1} className="visually-hidden">
          {t('simpleApp.align.strength')}
        </h1>
        <div className="sm-percent">
          {percent}
          <small>%</small>
        </div>
        <div className="sm-word" aria-live="polite">
          <SimpleIcon name={icon} />
          {t(`simpleApp.align.level.${word}`)}
        </div>
      </div>
      <div className={`sm-strength-bar ${tone}`}>
        <div>
          <i style={{ width: `${String(percent)}%` }} />
        </div>
        {best > 0 && (
          <>
            <u style={{ left: `${String(best)}%` }} />
            <s style={{ left: `${String(Math.min(BEST_FITS.to, Math.max(BEST_FITS.from, best)))}%` }}>{t('simpleApp.align.best', { percent: best })}</s>
          </>
        )}
      </div>
      <p className="sm-corrections-line">
        {t('simpleApp.align.corrections')}: <b className={tone}>{corrections ?? t('simpleApp.align.noFigure')}</b> <span>{t('simpleApp.align.goodBelow')}</span>
      </p>
      <p className="sm-say sm-strong">{t(`simpleApp.align.advice.${word}`)}</p>
    </PhoneFrame>
  );
}
