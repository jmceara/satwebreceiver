// SPDX-License-Identifier: GPL-3.0-or-later

import { RotateCcw } from 'lucide-react';
import { useEffect, useState } from 'react';

import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { findPeaks, noiseFloorDb, type Peak, type PeakHold } from './peakHold';

/** Decay choices, dB per second; 0 holds until reset. */
export const DECAY_CHOICES = [0, 1, 3, 10] as const;
const PEAK_COUNT = 5;
export const THRESHOLD_DB = 10;
/** Separation between listed peaks, as a fraction of the span (about 2 %). */
export const SEPARATION_FRACTION = 1 / 50;
const REFRESH_MS = 500;

interface PeakHoldCardProps {
  readonly hold: PeakHold;
  readonly enabled: boolean;
  readonly onEnabledChange: (enabled: boolean) => void;
}

/** Peak hold controls and the list of the strongest peaks of the held trace. */
export function PeakHoldCard({ hold, enabled, onEnabledChange }: PeakHoldCardProps) {
  const { t, formatNumber } = useI18n();
  const [decay, setDecay] = useState(0);
  const [peaks, setPeaks] = useState<readonly Peak[]>([]);
  const [floor, setFloor] = useState<number | null>(null);

  useEffect(() => {
    if (!enabled) return;
    const refresh = () => {
      if (hold.empty) {
        setPeaks([]);
        setFloor(null);
        return;
      }
      const separation = Math.max(2, Math.round(hold.levels.length * SEPARATION_FRACTION));
      setPeaks(findPeaks(hold.levels, hold, { count: PEAK_COUNT, minSeparationBins: separation, thresholdDb: THRESHOLD_DB }));
      setFloor(noiseFloorDb(hold.levels));
    };
    refresh();
    const timer = setInterval(refresh, REFRESH_MS);
    return () => {
      clearInterval(timer);
    };
  }, [hold, enabled]);

  const decayLabel = (value: number) =>
    value === 0 ? t('spectrum.peak.decayNone') : t('spectrum.units.dbPerSecond', { value: formatNumber(value) });
  const shown = enabled ? peaks : [];
  const one = { minimumFractionDigits: 1, maximumFractionDigits: 1 };

  return (
    <Card>
      <CardHeader
        title={t('spectrum.peak.title')}
        actions={
          <Button
            disabled={!enabled}
            onClick={() => {
              hold.reset();
              setPeaks([]);
              setFloor(null);
            }}
          >
            <Icon icon={RotateCcw} />
            {t('spectrum.peak.reset')}
          </Button>
        }
      />
      <CardBody>
        <div className="spectrum-controls">
          <Switch
            label={t('spectrum.peak.toggle')}
            help={t('spectrum.peak.toggleHelp')}
            checked={enabled}
            onChange={(event) => {
              onEnabledChange(event.target.checked);
            }}
          />
          <div className="form-grid">
            <Field label={t('spectrum.peak.decay')} help={t('spectrum.peak.decayHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={decay}
                  onChange={(event) => {
                    const value = Number(event.target.value);
                    setDecay(value);
                    hold.setDecay(value);
                  }}
                >
                  {DECAY_CHOICES.map((value) => (
                    <option key={value} value={value}>
                      {decayLabel(value)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
          </div>
          {enabled && shown.length === 0 && <p className="spectrum-note">{t('spectrum.peak.none')}</p>}
          {shown.length > 0 && (
            <table className="spectrum-peaks">
              <caption>
                {t('spectrum.peak.listTitle', {
                  floor: floor === null ? '' : formatNumber(floor, one),
                  threshold: formatNumber(THRESHOLD_DB),
                })}
              </caption>
              <thead>
                <tr>
                  <th scope="col">{t('spectrum.peak.rank')}</th>
                  <th scope="col">{t('spectrum.peak.frequency')}</th>
                  <th scope="col">{t('spectrum.peak.level')}</th>
                </tr>
              </thead>
              <tbody>
                {shown.map((peak, rank) => (
                  <tr key={peak.index}>
                    <td>{rank + 1}</td>
                    <td>
                      {t('spectrum.units.mhz', {
                        value: formatNumber(peak.frequencyHz / 1e6, { minimumFractionDigits: 4, maximumFractionDigits: 4 }),
                      })}
                    </td>
                    <td>{t('spectrum.units.dbfs', { value: formatNumber(peak.levelDb, one) })}</td>
                  </tr>
                ))}
              </tbody>
            </table>
          )}
        </div>
      </CardBody>
    </Card>
  );
}
