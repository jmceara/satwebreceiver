// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useId } from 'react';

import type { ApiClient } from '../../api/client';
import { useRequest } from '../../api/useRequest';
import { Switch } from '../../components/Switch';
import { cx } from '../../components/cx';
import { useI18n } from '../../i18n/useI18n';
import { useSeriesLabel } from '../../shared/charts/seriesLabel';
import { GroupToggle } from './GroupToggle';
import { groupsOf, knownSeries, selects, setChosen, type KnownSeries } from './metricsSeries';

export type MetricsSeriesApi = Partial<Pick<ApiClient, 'getMetricsSeries'>>;

interface MetricsSeriesChoiceProps {
  readonly api: MetricsSeriesApi;
  /** `monitoring.metricsHistory.series`; `undefined` while the station chooses. */
  readonly value: readonly string[] | undefined;
  readonly onChange: (value: readonly string[] | undefined) => void;
}

/**
 * Which measurements have a history (task 425): the station's own choice, or the ones ticked here, against the number
 * of series the station has memory for. What is ticked is stored by the Save of the page.
 */
export function MetricsSeriesChoice({ api, value, onChange }: MetricsSeriesChoiceProps) {
  const { t, formatNumber } = useI18n();
  const label = useSeriesLabel();
  const countId = useId();
  const list = useRequest(useCallback((signal: AbortSignal) => api.getMetricsSeries?.({ signal }) ?? Promise.resolve(null), [api]));
  const known = list.data === null ? [] : knownSeries(list.data);
  const capacity = list.data?.capacity ?? 96;
  const bytes = list.data?.bytesPerSeries ?? null;
  const entries = value ?? [];
  const chosen = known.filter((series) => entries.some((entry) => selects(entry, series.name)));
  const absent = entries.filter((entry) => !known.some((series) => selects(entry, series.name)));
  const count = chosen.length + absent.length;
  const leftOut = known.filter((series) => series.state === 'cap');
  const set = (names: readonly string[], on: boolean) => {
    onChange(setChosen(entries, known, names, on));
  };
  const stateText = (series: KnownSeries) =>
    series.state === 'kept' ? t('metricsHistory.kept') : series.state === 'cap' ? t('metricsHistory.leftOutCap') : t('metricsHistory.leftOutChoice');
  const option = (name: string, text: string, note: string) => (
    <label key={name} className="kind-option">
      <input
        type="checkbox"
        checked={entries.some((entry) => selects(entry, name))}
        onChange={(event) => {
          set([name], event.target.checked);
        }}
      />
      <span>
        {text} <span className="field-help">{note}</span>
      </span>
    </label>
  );
  return (
    <div className="metrics-series-choice">
      <Switch
        label={t('metricsHistory.choose')}
        help={t('metricsHistory.chooseHelp', { capacity })}
        checked={value !== undefined}
        disabled={value === undefined && known.length === 0}
        onChange={(event) => {
          // The choice starts from what the station keeps now, so turning it on changes nothing by itself.
          onChange(event.target.checked ? known.filter((series) => series.state === 'kept').map((series) => series.name) : undefined);
        }}
      />
      {list.status === 'error' && <p className="field-help">{t('metricsHistory.seriesUnavailable')}</p>}
      {value === undefined && leftOut.length > 0 && (
        <details>
          <summary>{t('metricsHistory.leftOutCount', { count: leftOut.length, capacity })}</summary>
          <p className="field-help">{leftOut.map((series) => label(series.name)).join(', ')}</p>
        </details>
      )}
      {value !== undefined && (
        <>
          <p id={countId} role="status" className={cx(count > capacity || count === 0 ? 'field-error' : 'field-help')}>
            {count === 0
              ? t('metricsHistory.chooseOne')
              : bytes === null
                ? t('metricsHistory.count', { count, capacity })
                : t('metricsHistory.countMemory', {
                    count,
                    capacity,
                    megabytes: formatNumber((Math.min(count, capacity) * bytes) / 1_000_000, { maximumFractionDigits: 1 }),
                  })}
            {count > capacity && ` ${t('metricsHistory.overCap')}`}
          </p>
          <p className="field-help">{t('metricsHistory.notChosenHelp')}</p>
          <div className="metrics-series-groups">
            {groupsOf(known).map(([group, members]) => (
              <fieldset key={group} className="kind-list">
                <legend className="field-label">{group}</legend>
                <GroupToggle
                  groupName={group}
                  total={members.length}
                  chosen={members.filter((series) => chosen.includes(series)).length}
                  onSet={(on) => {
                    set(
                      members.map((series) => series.name),
                      on,
                    );
                  }}
                />
                {members.map((series) => option(series.name, label(series.name), stateText(series)))}
              </fieldset>
            ))}
            {absent.length > 0 && (
              <fieldset className="kind-list">
                <legend className="field-label">{t('metricsHistory.absent')}</legend>
                {absent.map((entry) => option(entry, label(entry), t('metricsHistory.absentHelp')))}
              </fieldset>
            )}
          </div>
        </>
      )}
    </div>
  );
}
