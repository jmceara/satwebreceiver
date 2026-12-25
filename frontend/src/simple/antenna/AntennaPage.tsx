// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon } from '../icons';
import { SIMPLE_ALIGN } from '../place';
import type { SimpleSignal } from '../reception';
import { useStation } from '../useStation';
import { compassPoint, heightWord } from './aim';
import { DirectionFigure, SignalFigure } from './drawings';
import { CorrectionsBox } from './pieces';
import { useTarget } from './useTarget';

const LOOK: Record<SimpleSignal, { readonly tone: string; readonly waves: number }> = {
  checking: { tone: 'sm-muted', waves: 0 },
  good: { tone: 'sm-ok', waves: 3 },
  weak: { tone: 'sm-warn', waves: 1 },
  none: { tone: 'sm-bad', waves: 0 },
  unplugged: { tone: 'sm-bad', waves: 0 },
  unreachable: { tone: 'sm-bad', waves: 0 },
};

/** *Antenna*: how the signal is, the way to align again, the one figure and where the antenna should point. */
export function AntennaPage() {
  const { t } = useI18n();
  const { signal, level } = useStation();
  const { data } = useTarget();
  const { tone, waves } = LOOK[signal];
  const canAlign = signal !== 'unplugged' && signal !== 'unreachable';
  return (
    <div className="sm-antenna">
      <div className="sm-antenna-state">
        <SignalFigure tone={tone} waves={waves} crossed={waves === 0 && signal !== 'checking'} />
        <h1 tabIndex={-1} className={tone}>
          {t(`simpleApp.signal.${signal}`)}
        </h1>
        <p>{t(`simpleApp.antennaPage.${signal}`)}</p>
      </div>
      {signal === 'none' && (
        <div className="sm-box">
          <b>{t('simpleApp.antennaPage.firstTitle')}</b>
          <ol className="sm-steps">
            <li>{t('simpleApp.antennaPage.rain')}</li>
            <li>{t('simpleApp.antennaPage.obstacle')}</li>
            <li>{t('simpleApp.antennaPage.cable')}</li>
            <li>{t('simpleApp.antennaPage.moved')}</li>
          </ol>
        </div>
      )}
      {canAlign && (
        <Link className={`sm-btn${signal === 'good' ? '' : ' sm-primary'}`} to={SIMPLE_ALIGN}>
          <SimpleIcon name="antenna" />
          <span>{t('simpleApp.antennaPage.again')}</span>
        </Link>
      )}
      <CorrectionsBox level={level} />
      {data !== null && data.target !== null && (
        <div className="sm-box sm-direction">
          <DirectionFigure azimuth={data.target.azimuth} />
          <div>
            <h2>{t('simpleApp.antennaPage.where')}</h2>
            <p className="sm-muted">
              {t('simpleApp.antennaPage.whereText', {
                direction: t(`simpleApp.align.point.${compassPoint(data.target.azimuth)}`),
                height: t(`simpleApp.align.height.${heightWord(data.target.elevation)}`),
                satellite: data.satellite,
              })}
            </p>
          </div>
        </div>
      )}
    </div>
  );
}
