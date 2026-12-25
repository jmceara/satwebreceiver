// SPDX-License-Identifier: GPL-3.0-or-later

import type { HistoryRange, SeriesHistory } from '../../../api/metricsHistory';
import { RANGE_SECONDS } from '../../../api/metricsHistory';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { formatPlain, thresholdState, unitSymbol } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { Sparkline } from '../../../shared/charts/Sparkline';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import { changeOf, digitsOf, increaseBetween, meanBetween, type KeyFigure } from '../data/keyFigures';
import { livePacketLoss, lossShare, PACKET_LOSS, PACKET_LOSS_SOURCES } from '../data/packetLoss';
import { useHistory, usePageData } from '../data/PageData';
import { panelSeries } from '../data/panelSeries';
import type { ReadyCatalogue } from './HistoryGate';
import { liveValueOf } from './liveValue';
import { useRangeText } from './NumberCardWidget';

/** The names of the approved mockup, where a figure is counted since the reception started. */
const NAMES: Readonly<Record<string, TranslationKey>> = { [PACKET_LOSS]: 'chain.card.loss', 'pipeline.images_received': 'chain.card.images', 'pipeline.snr_db': 'chain.gauge.snr' };

/** The ends of the range that are compared: a twentieth of it each, five minutes at most. */
const partOf = (range: HistoryRange) => Math.min(300, RANGE_SECONDS[range] / 20);

/** A measurement at the end of the range and at its start; a counter against zero, so its change is what it grew. */
export function rangeFigure(name: string, series: ReadonlyMap<string, SeriesHistory>, range: HistoryRange): KeyFigure {
  const part = partOf(range);
  if (name === PACKET_LOSS) {
    const [received, lost] = PACKET_LOSS_SOURCES.map((source) => series.get(source)?.points ?? []);
    const end = received?.at(-1)?.[0] ?? 0;
    // A step may be longer than the part.
    const wide = Math.max(part, 2 * ((received?.at(-1)?.[0] ?? 0) - (received?.at(-2)?.[0] ?? 0)));
    const share = (from: number) => lossShare(increaseBetween(received ?? [], from, from + wide), increaseBetween(lost ?? [], from, from + wide));
    return { value: share(end - wide), before: share(received?.[0]?.[0] ?? 0) };
  }
  const history = series.get(name);
  const points = history?.points ?? [];
  const first = points[0]?.[0] ?? 0;
  const end = points.at(-1)?.[0] ?? 0;
  if (history?.kind === 'counter') {
    const grown = increaseBetween(points, first, end);
    return { value: grown, before: grown === null ? null : 0 };
  }
  return { value: history?.latest?.value ?? null, before: meanBetween(points, first - 1, first + part) };
}

function Card({ name, catalogue }: { readonly name: string; readonly catalogue: ReadyCatalogue }) {
  const { t, formatNumber } = useI18n();
  const labelOf = useSeriesLabel();
  const rangeText = useRangeText();
  const range = usePageSettings().range ?? DEFAULT_PAGE_RANGE;
  const { monitor, hasHistory, askFor } = usePageData();
  const info = catalogue.byName.get(name);
  const history = useHistory(info === undefined ? [] : [name], range);
  const answer = history.series.get(name);
  const counter = info?.kind === 'counter';
  const value = monitor.status !== 'ready' ? null : name === PACKET_LOSS ? livePacketLoss(monitor.measurement) : liveValueOf(monitor.measurement(name));
  const unit = counter ? '' : unitSymbol(info?.unit ?? '');
  const digits = digitsOf(name);
  const write = (number: number) => (digits === null ? formatPlain(number, formatNumber) : formatNumber(number, { minimumFractionDigits: digits, maximumFractionDigits: digits }));
  const nameKey = NAMES[name];
  const title = nameKey === undefined ? labelOf(name) : t(nameKey);
  const figure = rangeFigure(name, history.series, range);
  const change = changeOf(name, figure);
  const state = thresholdState(counter ? null : value, info?.thresholds ?? null);
  const { values } = panelSeries(answer, 60);
  const body = (
    <>
      <span className="figure-name">{title}</span>
      <span className="figure-value" data-state={state === 'warning' || state === 'error' ? state : undefined}>
        {value === null ? '—' : write(value)}
        {value !== null && unit !== '' && <small>{unit}</small>}
        {(state === 'warning' || state === 'error') && <span className="visually-hidden"> {t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</span>}
      </span>
      <span className="figure-change" data-tone={counter ? undefined : (change?.tone ?? undefined)}>
        {change === null ? (
          t(info === undefined ? 'mission.figure.notKept' : 'mission.figure.noChange')
        ) : change.direction === 'steady' ? (
          t(counter ? 'chain.card.noneIn' : 'chain.card.same', { range: rangeText(range) })
        ) : (
          <>
            <span aria-hidden="true">{change.direction === 'up' ? '▲ ' : '▼ '}</span>
            <span className="visually-hidden">{t(change.direction === 'up' ? 'cards.delta.up' : 'cards.delta.down')} </span>
            {t('chain.card.change', { amount: `${write(change.amount)}${unit === '' ? '' : ` ${unit}`}`, range: rangeText(range) })}
          </>
        )}
      </span>
      {values.some((entry) => entry !== null) && (
        <Sparkline values={values} label={t('cards.sparkline', { name: title, range: rangeText(range), min: write(answer?.summary.min ?? 0), max: write(answer?.summary.max ?? 0) })} />
      )}
    </>
  );
  return (
    <li>
      {hasHistory && info !== undefined ? (
        <button
          type="button"
          className="figure-card"
          data-figure={name}
          title={t('chain.card.open')}
          onClick={() => {
            askFor(name);
          }}
        >
          {body}
        </button>
      ) : (
        <div className="figure-card" data-figure={name}>
          {body}
        </div>
      )}
    </li>
  );
}

/** The key figures of style C (task 414, look of the approved mockup): cards that open their measurement in the history of the page. */
export function FigureCards({ names, catalogue }: { readonly names: readonly string[]; readonly catalogue: ReadyCatalogue }) {
  return (
    <ul className="figure-cards">
      {names.map((name) => (
        <Card key={name} name={name} catalogue={catalogue} />
      ))}
    </ul>
  );
}
