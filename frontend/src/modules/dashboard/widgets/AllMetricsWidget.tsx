// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowRight, ArrowUp, ChevronRight, Pin, PinOff } from 'lucide-react';
import { useId, useMemo, useState } from 'react';

import type { SeriesHistory, SeriesInfo } from '../../../api/metricsHistory';
import { EmptyState } from '../../../components/EmptyState';
import { Icon } from '../../../components/Icon';
import { Input } from '../../../components/Input';
import { useI18n } from '../../../i18n/useI18n';
import { counterIncreases, endsOf, formatSigned, formatWithUnit, thresholdState, trendOf, valuesOf, type TrendDirection } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';
import { usePageActions } from '../../../shared/widgets/pageActions';
import { usePageSettings } from '../../../shared/widgets/pageSettings';
import { useHistory, usePageData } from '../data/PageData';
import { HistoryGate } from './HistoryGate';
import { DEFAULT_RANGE, liveValueOf, useRangeText } from './NumberCardWidget';

/** Points per series of the table: enough for the direction of the trend, small for 96 series. */
export const TABLE_POINTS = 12;

type SortKey = 'name' | 'value' | 'min' | 'max' | 'trend';
type Direction = 'ascending' | 'descending';

interface Row {
  readonly info: SeriesInfo;
  readonly label: string;
  readonly value: number | null;
  readonly min: number | null;
  readonly max: number | null;
  readonly trend: TrendDirection | null;
  readonly change: number | null;
}

const TREND_ORDER: Readonly<Record<TrendDirection, number>> = { down: 0, flat: 1, up: 2 };

function trendOfSeries(answer: SeriesHistory | undefined): { readonly trend: TrendDirection | null; readonly change: number | null } {
  if (answer === undefined) return { trend: null, change: null };
  const values = answer.kind === 'counter' ? counterIncreases(answer.points).values : valuesOf(answer.points).values;
  const { first, last } = endsOf(values);
  if (answer.kind === 'counter') {
    const change = answer.summary.change;
    return { trend: change === null ? null : change > 0 ? 'up' : 'flat', change };
  }
  return { trend: trendOf(first, last), change: first === null || last === null ? null : last - first };
}

/** Rows ordered by a key; a row without the value goes last in either direction. */
export function sortRows(rows: readonly Row[], key: SortKey, direction: Direction): readonly Row[] {
  const sign = direction === 'ascending' ? 1 : -1;
  const pick = (row: Row): number | string | null => {
    switch (key) {
      case 'name':
        return row.label.toLowerCase();
      case 'value':
        return row.value;
      case 'min':
        return row.min;
      case 'max':
        return row.max;
      case 'trend':
        return row.trend === null ? null : TREND_ORDER[row.trend];
    }
  };
  return [...rows].sort((a, b) => {
    const left = pick(a);
    const right = pick(b);
    if (left === null && right === null) return a.label.localeCompare(b.label);
    if (left === null) return 1;
    if (right === null) return -1;
    if (left < right) return -sign;
    if (left > right) return sign;
    return a.label.localeCompare(b.label);
  });
}

function TrendMark({ trend }: { readonly trend: TrendDirection | null }) {
  const { t } = useI18n();
  if (trend === null) return <span>—</span>;
  const icon = trend === 'up' ? ArrowUp : trend === 'down' ? ArrowDown : ArrowRight;
  return (
    <span className="am-trend" data-trend={trend}>
      <Icon icon={icon} />
      <span className="visually-hidden">{t(`allMetrics.trend.${trend}`)}</span>
    </span>
  );
}

function Table({ list }: { readonly list: readonly SeriesInfo[] }) {
  const { t, formatNumber } = useI18n();
  const labelOf = useSeriesLabel();
  const rangeText = useRangeText();
  const range = usePageSettings().range ?? DEFAULT_RANGE;
  const actions = usePageActions();
  const { monitor } = usePageData();
  const names = useMemo(() => list.map((entry) => entry.name), [list]);
  const history = useHistory(names, range, TABLE_POINTS);
  const [search, setSearch] = useState('');
  const [sort, setSort] = useState<{ readonly key: SortKey; readonly direction: Direction }>({ key: 'name', direction: 'ascending' });

  const rows = useMemo<readonly Row[]>(
    () =>
      list.map((info) => {
        const answer = history.series.get(info.name);
        const live = monitor.status === 'ready' ? liveValueOf(monitor.measurement(info.name)) : null;
        const { trend, change } = trendOfSeries(answer);
        return {
          info,
          label: labelOf(info.name),
          value: live ?? answer?.latest?.value ?? null,
          min: answer?.summary.min ?? null,
          max: answer?.summary.max ?? null,
          trend,
          change,
        };
      }),
    [list, history.series, monitor, labelOf],
  );

  const needle = search.trim().toLowerCase();
  const shown = sortRows(
    rows.filter((row) => needle === '' || row.info.name.includes(needle) || row.label.toLowerCase().includes(needle)),
    sort.key,
    sort.direction,
  );

  function header(key: SortKey, text: string) {
    const active = sort.key === key;
    return (
      <th scope="col" aria-sort={active ? sort.direction : 'none'}>
        <button
          type="button"
          className="am-sort"
          onClick={() => {
            setSort({ key, direction: active && sort.direction === 'ascending' ? 'descending' : 'ascending' });
          }}
        >
          {text}
          {active && <Icon icon={sort.direction === 'ascending' ? ArrowUp : ArrowDown} />}
        </button>
      </th>
    );
  }

  return (
    <div className="all-metrics">
      <div className="all-metrics-tools">
        <Input
          type="search"
          aria-label={t('allMetrics.search')}
          placeholder={t('allMetrics.search')}
          value={search}
          spellCheck={false}
          autoCapitalize="none"
          onChange={(event) => {
            setSearch(event.target.value);
          }}
        />
        <p role="status" className="field-help">
          {t('allMetrics.count', { shown: shown.length, total: rows.length, range: rangeText(range) })}
        </p>
      </div>
      {shown.length === 0 ? (
        <EmptyState icon={Pin} title={t('allMetrics.noMatch')} />
      ) : (
        <div className="all-metrics-scroll" role="region" aria-label={t('allMetrics.region')} tabIndex={0}>
          <table className="all-metrics-table">
            <caption className="visually-hidden">{t('allMetrics.caption', { range: rangeText(range) })}</caption>
            <thead>
              <tr>
                <th scope="col">
                  <span className="visually-hidden">{t('allMetrics.pin')}</span>
                </th>
                {header('name', t('allMetrics.name'))}
                {header('value', t('allMetrics.value'))}
                {header('trend', t('allMetrics.trend.label'))}
                {header('min', t('allMetrics.min'))}
                {header('max', t('allMetrics.max'))}
              </tr>
            </thead>
            <tbody>
              {shown.map((row) => {
                const pinned = actions?.pinnedSeries.has(row.info.name) ?? false;
                const state = thresholdState(row.value, row.info.thresholds);
                return (
                  <tr key={row.info.name} data-state={state ?? 'none'}>
                    <td className="am-pin">
                      {actions !== null && (
                        <button
                          type="button"
                          className="icon-button"
                          aria-pressed={pinned}
                          aria-label={t(pinned ? 'allMetrics.unpinNamed' : 'allMetrics.pinNamed', { name: row.label })}
                          title={t(pinned ? 'allMetrics.unpinNamed' : 'allMetrics.pinNamed', { name: row.label })}
                          onClick={() => {
                            if (pinned) actions.unpinSeries(row.info.name);
                            else actions.pinSeries(row.info.name);
                          }}
                        >
                          <Icon icon={pinned ? PinOff : Pin} />
                        </button>
                      )}
                    </td>
                    <th scope="row" className="am-name">
                      <span>{row.label}</span>
                      {row.label !== row.info.name && <span className="am-code">{row.info.name}</span>}
                    </th>
                    <td data-label={t('allMetrics.value')}>
                      {formatWithUnit(row.value, row.info.unit, formatNumber)}
                      {(state === 'warning' || state === 'error') && <span className="am-state"> {t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</span>}
                    </td>
                    <td data-label={t('allMetrics.trend.label')}>
                      <TrendMark trend={row.trend} />
                      {row.change !== null && row.trend !== null && <span className="am-change"> {formatSigned(row.change, row.info.unit, formatNumber)}</span>}
                    </td>
                    <td data-label={t('allMetrics.min')}>{formatWithUnit(row.min, row.info.unit, formatNumber)}</td>
                    <td data-label={t('allMetrics.max')}>{formatWithUnit(row.max, row.info.unit, formatNumber)}</td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      {history.status === 'error' && <p className="field-help">{t('cards.historyError')}</p>}
    </div>
  );
}

/**
 * *All metrics* (task 409): every series the station keeps, with its value now, the trend and the minimum and maximum of the
 * range of the page; searchable, sortable, and each row can be pinned to the dashboard as a number card. It is a closed row at
 * the end of the page until the person opens it, and asks for no history before that.
 */
function Disclosure({ list }: { readonly list: readonly SeriesInfo[] }) {
  const { t } = useI18n();
  const [open, setOpen] = useState(false);
  const panelId = useId();
  return (
    <div className="metrics-fold">
      <h3>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={panelId}
          onClick={() => {
            setOpen(!open);
          }}
        >
          <Icon icon={ChevronRight} />
          <span className="metrics-fold-title">{t('widgets.types.allMetrics.title')}</span>
          <span className="metrics-fold-count">{t('allMetrics.figures', { count: list.length })}</span>
        </button>
      </h3>
      <div id={panelId} className="metrics-fold-panel" hidden={!open}>
        {open && <Table list={list} />}
      </div>
    </div>
  );
}

export default function AllMetricsWidget() {
  return <HistoryGate>{(catalogue) => <Disclosure list={catalogue.list.series} />}</HistoryGate>;
}
