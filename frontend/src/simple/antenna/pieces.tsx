// SPDX-License-Identifier: GPL-3.0-or-later

import { useCan } from '../../app/permissions';
import { useI18n } from '../../i18n/useI18n';
import { SimpleIcon, type SimpleIconName } from '../icons';
import { SimpleNote } from '../pieces';
import { SIMPLE_SETTINGS, SIMPLE_SETUP } from '../place';
import { useSaving } from '../settings/useSaving';
import { useStation } from '../useStation';
import type { LevelWord, SignalLevel } from './level';

export const LEVEL_LOOK: Record<LevelWord, { readonly tone: string; readonly icon: SimpleIconName }> = {
  none: { tone: 'sm-bad', icon: 'signalNone' },
  weak: { tone: 'sm-warn', icon: 'signalWeak' },
  good: { tone: 'sm-ok', icon: 'checkCircle' },
  excellent: { tone: 'sm-ok', icon: 'checkCircle' },
};

/** What is missing before the station can tell where to point, and the way to answer it. */
export const MISSING_LOOK = {
  place: { title: 'noPlaceTitle', text: 'noPlaceText', action: 'setPlace', to: SIMPLE_SETTINGS, state: { ask: 'place' } },
  satellite: { title: 'noSatelliteTitle', text: 'noSatelliteText', action: 'chooseSatellite', to: SIMPLE_SETUP, state: null },
} as const;

/** The one technical figure of the Simple mode, with what is good. */
export function CorrectionsBox({ level }: { readonly level: SignalLevel }) {
  const { t } = useI18n();
  const { corrections, word } = level;
  const good = word === 'good' || word === 'excellent';
  return (
    <div className="sm-box sm-corrections">
      <div>
        <h2>{t('simpleApp.align.corrections')}</h2>
        <p className="sm-muted">{t('simpleApp.align.correctionsHelp')}</p>
      </div>
      <div className={corrections === null ? 'sm-muted' : good ? 'sm-ok' : 'sm-warn'}>
        <strong>{corrections ?? t('simpleApp.align.noFigure')}</strong>
        <span>
          {corrections === null ? (
            t('simpleApp.align.noReading')
          ) : (
            <>
              <SimpleIcon name={good ? 'checkCircle' : 'warning'} />
              {t(good ? 'simpleApp.align.below' : 'simpleApp.align.above')}
            </>
          )}
        </span>
      </div>
    </div>
  );
}

/** The strength in a line and a bar. */
export function StrengthMeter({ level }: { readonly level: SignalLevel }) {
  const { t } = useI18n();
  const look = LEVEL_LOOK[level.word];
  return (
    <div>
      <div className={`sm-strength ${look.tone}`}>
        <SimpleIcon name={look.icon} />
        <span>{t('simpleApp.align.strengthLine', { word: t(`simpleApp.align.level.${level.word}`).toLowerCase(), percent: level.percent })}</span>
      </div>
      <div className="sm-disk">
        <i style={{ width: `${String(level.percent)}%` }} />
      </div>
    </div>
  );
}

/**
 * Without the difference between the two norths the compass can be wrong by more than twenty degrees, so it is not used. The
 * station gets it from one public address, only when the person asks (ADR-033, decision 3).
 */
export function NorthNote({ onDone }: { readonly onDone: () => void }) {
  const { t } = useI18n();
  const { api } = useStation().services;
  const canGet = useCan('satellites.manage');
  const getting = useSaving(onDone);
  return (
    <SimpleNote
      tone={getting.failure === null ? 'warn' : 'bad'}
      icon="warning"
      title={t(getting.failure === null ? 'simpleApp.align.northTitle' : 'simpleApp.align.northFailed')}
      alert={getting.failure !== null}
      action={
        canGet ? (
          <button type="button" className="sm-btn" disabled={getting.busy} onClick={() => void getting.run(() => api.updateMagneticModel().then(() => undefined))}>
            {t(getting.busy ? 'simpleApp.align.northBusy' : 'simpleApp.align.northGet')}
          </button>
        ) : undefined
      }
    >
      {t(getting.failure === null ? 'simpleApp.align.northText' : 'simpleApp.align.northFailedText')}
    </SimpleNote>
  );
}
