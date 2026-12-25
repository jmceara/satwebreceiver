// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useMemo, useState } from 'react';
import { Link, useNavigate, useSearchParams } from 'react-router';

import { useI18n } from '../../i18n/useI18n';
import { useMediaQuery } from '../../layout/useMediaQuery';
import { usePageVisible } from '../../modules/spectrum/useSpectrumStream';
import { FIRST_RUN_STEPS, FIRST_RUN_TOTAL } from '../first-run/firstRunStep';
import { SimpleIcon } from '../icons';
import { SimpleNote } from '../pieces';
import { FIRST_RUN_QUERY, LATER_QUERY, SIMPLE_ANTENNA, SIMPLE_FIRST_PICTURE, SIMPLE_PHONE } from '../place';
import { QuestionFrame } from '../QuestionFrame';
import { useStation } from '../useStation';
import { bearing, compassPoint, heightWord } from './aim';
import { DirectionFigure, HeightFigure } from './drawings';
import { MISSING_LOOK, NorthNote, StrengthMeter } from './pieces';
import { qrModules } from './qrCode';
import { useLevel } from './useLevel';
import { useTarget, type AntennaTarget } from './useTarget';

/** Between two questions about the phone. */
const PHONE_INTERVAL_MS = 3_000;

/** Whether the phone has its alignment open now. */
function usePhoneConnected(): boolean {
  const { api } = useStation().services;
  const visible = usePageVisible();
  const [connected, setConnected] = useState(false);
  useEffect(() => {
    if (!visible) return undefined;
    const controller = new AbortController();
    let timer: ReturnType<typeof setTimeout> | null = null;
    const ask = () => {
      void api
        .getAlignmentPhone({ signal: controller.signal })
        .then(
          (answer) => answer.connected,
          () => false,
        )
        .then((answer) => {
          if (controller.signal.aborted) return;
          setConnected(answer);
          timer = setTimeout(ask, PHONE_INTERVAL_MS);
        });
    };
    ask();
    return () => {
      controller.abort();
      if (timer !== null) clearTimeout(timer);
    };
  }, [api, visible]);
  return connected;
}

/** An address that only this computer understands is of no use to a phone. */
const onlyHere = (host: string) => host === 'localhost' || host.endsWith('.localhost') || host === '[::1]' || /^127\./.test(host);

/**
 * What the phone will meet at the address of this page, said before it is there. `compassless`: the sensors of a phone need
 * HTTPS. `warning`: the station made its own certificate, which no phone knows. `null`: nothing to announce, or not known.
 */
type Announced = 'compassless' | 'warning' | null;

function useAnnounced(): Announced {
  const { api } = useStation().services;
  const plain = window.location.protocol === 'http:';
  const [generated, setGenerated] = useState(false);
  useEffect(() => {
    if (plain) return undefined;
    const controller = new AbortController();
    api.getStationCertificate({ signal: controller.signal }).then(
      ({ https }) => {
        if (!controller.signal.aborted) setGenerated(https === 'generated');
      },
      () => undefined,
    );
    return () => {
      controller.abort();
    };
  }, [api, plain]);
  return plain ? 'compassless' : generated ? 'warning' : null;
}

/** Pointing the antenna, on the screen where the person is: with the phone, by its QR code, or without it. */
export function AlignPage() {
  const { t } = useI18n();
  const navigate = useNavigate();
  const [query] = useSearchParams();
  const first = query.has(FIRST_RUN_QUERY);
  const narrow = useMediaQuery('(max-width: 639.98px)');
  const request = useTarget();
  const connected = usePhoneConnected();
  const announced = useAnnounced();
  const [alone, setAlone] = useState(false);

  const back = () => void navigate(SIMPLE_ANTENNA);
  const frame = {
    step: first ? { number: FIRST_RUN_STEPS.length + 1, total: FIRST_RUN_TOTAL } : null,
    name: first ? undefined : t('simpleApp.align.name'),
    onBack: first ? null : back,
  };
  const later = first ? (
    <Link className="sm-link" to={`${SIMPLE_FIRST_PICTURE}?${LATER_QUERY}=1`}>
      {t('simpleApp.align.later')}
    </Link>
  ) : null;

  const { data } = request;
  if (data === null)
    return (
      <QuestionFrame {...frame} title={t('simpleApp.align.title')} lead={null} footer={later}>
        {request.status === 'error' ? (
          <SimpleNote
            tone="bad"
            icon="warning"
            title={t('simpleApp.align.noAnswer')}
            action={
              <button type="button" className="sm-btn" onClick={request.reload}>
                {t('simpleApp.tryAgain')}
              </button>
            }
          >
            {t('simpleApp.failure.noAnswer')}
          </SimpleNote>
        ) : (
          <p role="status" aria-busy="true">
            {t('simpleApp.loading')}
          </p>
        )}
      </QuestionFrame>
    );
  if (data.target === null) {
    const missing = MISSING_LOOK[data.missing ?? 'place'];
    return (
      <QuestionFrame {...frame} title={t('simpleApp.align.title')} lead={null} footer={later}>
        <SimpleNote
          tone="warn"
          icon="pin"
          title={t(`simpleApp.align.${missing.title}`)}
          action={
            <Link className="sm-btn sm-primary" to={missing.to} state={missing.state}>
              {t(`simpleApp.align.${missing.action}`)}
            </Link>
          }
        >
          {t(`simpleApp.align.${missing.text}`)}
        </SimpleNote>
      </QuestionFrame>
    );
  }

  const phone = `${SIMPLE_PHONE}${first ? `?${FIRST_RUN_QUERY}=1` : ''}`;
  return (
    <QuestionFrame
      {...frame}
      title={t(connected ? 'simpleApp.align.phoneTitle' : narrow ? 'simpleApp.align.title' : 'simpleApp.align.withPhoneTitle')}
      lead={connected ? t('simpleApp.align.phoneText') : narrow ? t('simpleApp.align.narrowText', { satellite: data.satellite }) : t('simpleApp.align.withPhoneText')}
      footer={
        <>
          {later}
          <Link className={`sm-btn${alone || connected ? ' sm-primary' : ''}`} to={first ? SIMPLE_FIRST_PICTURE : SIMPLE_ANTENNA}>
            {t('simpleApp.align.done')}
          </Link>
        </>
      }
    >
      {data.declination === null && <NorthNote onDone={request.reload} />}
      {connected ? (
        <>
          <SimpleNote tone="ok" icon="checkCircle" title={t('simpleApp.align.connected')}>
            {t('simpleApp.align.connectedText')}
          </SimpleNote>
          <div className="sm-box">
            <LiveStrength />
          </div>
        </>
      ) : narrow ? (
        <>
          <div className="sm-box">
            <ol className="sm-steps">
              <li>{t('simpleApp.align.take')}</li>
              <li>{t('simpleApp.align.rest')}</li>
              <li>{t('simpleApp.align.follow')}</li>
            </ol>
          </div>
          <Link className="sm-btn sm-primary" to={phone}>
            <SimpleIcon name="phone" />
            <span>{t('simpleApp.align.start')}</span>
          </Link>
        </>
      ) : (
        <PhoneCode announced={announced} />
      )}
      <div>
        <details
          className="sm-more"
          open={alone}
          onToggle={(event) => {
            setAlone(event.currentTarget.open);
          }}
        >
          <summary>
            {t('simpleApp.align.without')}
            <SimpleIcon name="go" />
          </summary>
          <div>{alone && <WithoutPhone data={data} />}</div>
        </details>
        {!narrow && announced === null && (
          <details className="sm-more">
            <summary>
              {t('simpleApp.align.warningTitle')}
              <SimpleIcon name="go" />
            </summary>
            <div className="sm-muted">{t('simpleApp.align.warningText')}</div>
          </details>
        )}
      </div>
    </QuestionFrame>
  );
}

function LiveStrength() {
  return <StrengthMeter level={useLevel()} />;
}

/** The code that opens the alignment on the phone, at the address this page has. */
function PhoneCode({ announced }: { readonly announced: Announced }) {
  const { t } = useI18n();
  const { origin, host, hostname } = window.location;
  const address = origin + SIMPLE_PHONE;
  const code = useMemo(() => qrModules(address), [address]);
  if (onlyHere(hostname))
    return (
      <SimpleNote tone="warn" icon="phone" title={t('simpleApp.align.onlyHereTitle')}>
        {t('simpleApp.align.onlyHereText')}
      </SimpleNote>
    );
  const notice =
    announced === 'warning' ? (
      <SimpleNote tone="info" icon="phone" title={t('simpleApp.align.expect.title')}>
        <p>{t('simpleApp.align.expect.why')}</p>
        <ul className="sm-expect">
          <li>{t('simpleApp.align.expect.android')}</li>
          <li>{t('simpleApp.align.expect.iphone')}</li>
        </ul>
        <p>
          {`${t('simpleApp.align.expect.only')} `}
          <b className="sm-address">{host}</b>
        </p>
      </SimpleNote>
    ) : announced === 'compassless' ? (
      <SimpleNote tone="info" icon="phone" title={t('simpleApp.align.compassless.title')}>
        {t('simpleApp.align.compassless.text')}
      </SimpleNote>
    ) : null;
  if (code === null)
    return (
      <>
        {notice}
        <SimpleNote tone="info" icon="phone" title={t('simpleApp.align.openTitle')}>
          <span className="sm-address">{address}</span>
        </SimpleNote>
      </>
    );
  const size = String(code.length);
  return (
    <>
      {notice}
      <div className="sm-qr">
        <div className="sm-qr-code">
          <svg viewBox={`0 0 ${size} ${size}`} role="img" aria-label={t('simpleApp.align.code')} shapeRendering="crispEdges">
            <path fill="#000" d={code.map((line, row) => line.map((dark, column) => (dark ? `M${String(column)} ${String(row)}h1v1h-1z` : '')).join('')).join('')} />
          </svg>
        </div>
        <p>{t('simpleApp.align.scan')}</p>
      </div>
    </>
  );
}

/** The same two movements with an ordinary compass, then the strength of the signal. */
function WithoutPhone({ data }: { readonly data: AntennaTarget }) {
  const { t } = useI18n();
  if (data.target === null) return null;
  const { azimuth, elevation } = data.target;
  return (
    <div className="sm-alone">
      <div className="sm-box">
        <DirectionFigure azimuth={azimuth} />
        <div>
          <b>{t('simpleApp.align.turnTo', { direction: t(`simpleApp.align.point.${compassPoint(azimuth)}`) })}</b>
          <p className="sm-muted">
            {data.declination === null
              ? t('simpleApp.align.fromMapNorth', { degrees: azimuth })
              : t('simpleApp.align.onCompass', { degrees: bearing(azimuth - data.declination) })}
          </p>
        </div>
      </div>
      <div className="sm-box">
        <HeightFigure elevation={elevation} />
        <div>
          <b>{t('simpleApp.align.tiltUp', { degrees: elevation })}</b>
          <p className="sm-muted">{t('simpleApp.align.tiltIs', { height: t(`simpleApp.align.height.${heightWord(elevation)}`) })}</p>
        </div>
      </div>
      <div className="sm-box sm-search-slowly">
        <b>{t('simpleApp.align.slowly')}</b>
        <p className="sm-muted">{t('simpleApp.align.slowlyText')}</p>
        <LiveStrength />
      </div>
    </div>
  );
}
