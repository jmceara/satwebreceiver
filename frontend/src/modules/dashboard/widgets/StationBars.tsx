// SPDX-License-Identifier: GPL-3.0-or-later

import { RANGE_SECONDS } from '../../../api/metricsHistory';
import { formatBytes } from '../../../components/bytes';
import { useI18n } from '../../../i18n/useI18n';
import { thresholdState, valuesOf } from '../../../shared/charts/historyModel';
import { PanelChart } from '../../../shared/charts/PanelChart';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { DEFAULT_PAGE_RANGE, usePageSettings } from '../../../shared/widgets/pageSettings';
import { useHistory, usePageData } from '../data/PageData';
import type { MonitorState } from '../useMonitor';
import { liveValueOf } from './liveValue';
import { useRangeText } from './NumberCardWidget';
import { useUptimeText } from './uptimeText';

const CPU = 'cpu.usage_percent';
/** The end of the bar of the temperature, unless the station sets its error threshold higher (approved mockup). */
const HOT_CELSIUS = 85;

/** The computer in style C (task 414, look of the approved mockup): four bars, the load of the processor, and what the station is. */
export function StationBars({ monitor }: { readonly monitor: Extract<MonitorState, { status: 'ready' }> }) {
  const { t, formatNumber } = useI18n();
  const uptimeText = useUptimeText();
  const rangeText = useRangeText();
  const { zoom, catalogue } = usePageData();
  const range = usePageSettings().range ?? DEFAULT_PAGE_RANGE;
  const kept = catalogue.status === 'ready' && catalogue.byName.has(CPU);
  const history = useHistory(kept ? [CPU] : [], range).series.get(CPU);
  const { measurement, snapshot } = monitor;
  const number = (name: string) => liveValueOf(measurement(name));
  const text = (name: string) => {
    const value = measurement(name)?.value;
    return typeof value === 'string' && value !== '' ? value : null;
  };
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const join = (...parts: readonly (string | null)[]) => parts.filter((part) => part !== null).join(', ');
  const cores = snapshot.measurements.filter((entry) => /^cpu\.core\d+_percent$/.test(entry.name)).length;
  const process = number('cpu.process_percent');
  const used = number('memory.used_bytes');
  const total = number('memory.total_bytes');
  const own = number('memory.process_bytes');
  const free = number('storage.volume0_available_bytes');
  const size = number('storage.volume0_total_bytes');
  const data = number('storage.data_bytes');
  const hot = Math.max(HOT_CELSIUS, measurement('temperature.cpu_celsius')?.thresholds?.error ?? 0);
  const uptime = number('general.uptime');
  const rows = [
    { key: 'cpu', name: CPU, unit: '%', end: 100, note: join(process === null ? null : t('chain.station.application', { value: `${formatNumber(process, { maximumFractionDigits: 1 })} %` }), cores === 0 ? null : t('chain.station.cores', { count: cores })) },
    { key: 'memory', name: 'memory.used_percent', unit: '%', end: 100, note: join(used === null || total === null ? null : t('chain.station.of', { used: bytes(used), total: bytes(total) }), own === null ? null : t('chain.station.application', { value: bytes(own) })) },
    { key: 'storage', name: 'storage.volume0_used_percent', unit: '%', end: 100, note: join(free === null || size === null ? null : t('chain.station.free', { free: bytes(free), total: bytes(size) }), data === null ? null : t('chain.station.data', { value: bytes(data) })) },
    { key: 'temperature', name: 'temperature.cpu_celsius', unit: '°C', end: hot, note: t('chain.station.scale', { value: formatNumber(hot) }) },
  ] as const;
  const now = Math.floor(Date.parse(snapshot.time) / 1000);
  const [from, to] = zoom ?? [now - RANGE_SECONDS[range], now];
  const { times, values } = valuesOf(history?.points ?? []);
  const version = text('general.version');
  const about = join(text('general.hardware_model'), text('general.os'), version === null ? null : t('chain.station.software', { version }));
  return (
    <div className="station-bars">
      {uptime !== null && (
        <WidgetHead place="extras">
          <span className="station-uptime">
            {t('chain.station.uptime')} <b>{uptimeText(uptime)}</b>
          </span>
        </WidgetHead>
      )}
      <dl>
        {rows.map((row) => {
          const value = number(row.name);
          const state = thresholdState(value, measurement(row.name)?.thresholds ?? null);
          const label = t(`computerHealth.${row.key}`);
          return (
            <div key={row.key} data-state={state === 'warning' || state === 'error' ? state : undefined}>
              <dt>{label}</dt>
              <dd className="station-bar" aria-hidden="true">
                <i style={{ width: `${String(value === null ? 0 : Math.max(0, Math.min(100, (value / row.end) * 100)))}%` }} />
              </dd>
              <dd className="station-value">
                {value === null ? '—' : `${formatNumber(value, { minimumFractionDigits: 1, maximumFractionDigits: 1 })} ${row.unit}`}
                {(state === 'warning' || state === 'error') && <span className="visually-hidden">, {t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}</span>}
              </dd>
              <dd className="station-note">{row.note === '' ? '\u00a0' : row.note}</dd>
            </div>
          );
        })}
      </dl>
      <p className="stage-chart-title">
        <span>{t('chain.station.cpuChart', { range: rangeText(range) })}</span>
        <span>%</span>
      </p>
      <PanelChart label={t('computerHealth.cpu')} unit="%" times={times} values={values} from={from} to={to} height={130} color="var(--series-1)" area />
      {about !== '' && <p className="station-about">{about}</p>}
    </div>
  );
}
