// SPDX-License-Identifier: GPL-3.0-or-later

import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { valuesOf } from '../../../shared/charts/historyModel';
import { Sparkline } from '../../../shared/charts/Sparkline';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import { usePageData, useHistory } from '../data/PageData';
import { HistoryGate, type ReadyCatalogue } from './HistoryGate';
import { liveValueOf } from './liveValue';
import { useRangeText } from './NumberCardWidget';

interface Dial {
  readonly series: string;
  readonly name: TranslationKey;
  readonly unit: string;
  readonly min: number;
  readonly max: number;
  readonly digits: number;
}
/** The scales of the approved mockup: what a GOES HRIT reception can show. */
const DIALS: readonly Dial[] = [
  { series: 'pipeline.snr_db', name: 'chain.gauge.snr', unit: 'dB', min: 0, max: 15, digits: 1 },
  { series: 'pipeline.mer_db', name: 'chain.gauge.mer', unit: 'dB', min: 0, max: 15, digits: 2 },
  { series: 'pipeline.carrier_offset_hz', name: 'chain.gauge.carrier', unit: 'Hz', min: -5_000, max: 5_000, digits: 0 },
];

function SignalDial({ dial, catalogue }: { readonly dial: Dial; readonly catalogue: ReadyCatalogue }) {
  const { t, formatNumber } = useI18n();
  const { monitor } = usePageData();
  const range = usePageSettings().range ?? DEFAULT_PAGE_RANGE;
  const rangeText = useRangeText();
  const kept = catalogue.byName.has(dial.series);
  const history = useHistory(kept ? [dial.series] : [], range).series.get(dial.series);
  const value = monitor.status === 'ready' ? liveValueOf(monitor.measurement(dial.series)) : null;
  const write = (number: number) => formatNumber(number, { minimumFractionDigits: dial.digits, maximumFractionDigits: dial.digits });
  const point = (number: number) => {
    const angle = Math.PI * (1 - Math.max(0, Math.min(1, (number - dial.min) / (dial.max - dial.min))));
    return `${(64 + 54 * Math.cos(angle)).toFixed(2)} ${(64 - 54 * Math.sin(angle)).toFixed(2)}`;
  };
  const arc = (from: number, to: number) => `M${point(from)}A54 54 0 0 1 ${point(to)}`;
  const start = dial.min < 0 ? 0 : dial.min;
  const name = t(dial.name);
  const { min, max } = history?.summary ?? { min: null, max: null };
  const values = valuesOf(history?.points ?? []).values;
  const [x = '0', y = '0'] = point(value ?? start).split(' ');
  return (
    <li className="signal-dial">
      <div
        {...(value === null
          ? { role: 'img', 'aria-label': `${name}: —` }
          : { role: 'meter', 'aria-label': name, 'aria-valuemin': dial.min, 'aria-valuemax': dial.max, 'aria-valuenow': Math.max(dial.min, Math.min(dial.max, value)), 'aria-valuetext': `${write(value)} ${dial.unit}` })}
      >
        <svg viewBox="0 0 128 78" aria-hidden="true" focusable="false">
          <path d={arc(dial.min, dial.max)} className="signal-track" />
          {value !== null && (
            <>
              <path d={arc(Math.min(start, value), Math.max(start, value))} className="signal-value" />
              <circle cx={x} cy={y} r="7" className="signal-knob" />
            </>
          )}
          <text x="64" y="66">{value === null ? '—' : write(value)}</text>
        </svg>
      </div>
      <div>
        <b>
          {dial.unit === 'dB' ? name : `${name}, ${dial.unit}`}
        </b>
        {min === null || max === null ? (
          <span>{t(kept ? 'charts.noValues' : 'cards.notKept')}</span>
        ) : (
          <>
            <Sparkline values={values} label={t('cards.sparkline', { name, range: rangeText(range), min: write(min), max: write(max) })} />
            <span>{t('chain.gauge.range', { min: write(min), max: write(max), range: rangeText(range) })}</span>
          </>
        )}
      </div>
    </li>
  );
}

/** SNR, MER and carrier offset on dials with fixed scales, each with its line over the range of the page (task 414). */
export default function SignalGaugesWidget() {
  return (
    <HistoryGate>
      {(catalogue) => (
        <ul className="signal-dials">
          {DIALS.map((dial) => (
            <SignalDial key={dial.series} dial={dial} catalogue={catalogue} />
          ))}
        </ul>
      )}
    </HistoryGate>
  );
}
