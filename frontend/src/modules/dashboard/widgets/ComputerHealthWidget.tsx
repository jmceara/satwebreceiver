// SPDX-License-Identifier: GPL-3.0-or-later

import type { Measurement } from '../../../api/types';
import { formatBytes } from '../../../components/bytes';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { StaleMark } from '../../../components/Value';
import { useI18n } from '../../../i18n/useI18n';
import { Gauge } from '../../../shared/charts/Gauge';
import { formatPlain, thresholdState } from '../../../shared/charts/historyModel';
import { useDashboardLook } from '../../../shared/widgets/look';
import { usePageData } from '../data/PageData';
import { liveValueOf } from './NumberCardWidget';
import { StationBars } from './StationBars';

/** Largest scale of the temperature dial, in degrees; a profile with a higher error threshold widens it. */
const MIN_TEMPERATURE_SCALE = 100;

function Dial({
  label,
  unit,
  measurement,
  max,
  detail,
  stale,
}: {
  readonly label: string;
  readonly unit: string;
  readonly measurement: Measurement | undefined;
  readonly max: number;
  readonly detail: string;
  readonly stale: boolean;
}) {
  const { t, formatNumber } = useI18n();
  const value = liveValueOf(measurement);
  const thresholds = measurement?.thresholds ?? null;
  const state = thresholdState(value, thresholds);
  return (
    <li className="dial">
      <Gauge
        value={value}
        min={0}
        max={max}
        state={state}
        label={label}
        valueText={value === null ? '—' : formatPlain(Math.round(value * 10) / 10, formatNumber)}
        unit={unit}
        marks={thresholds === null ? [] : [thresholds.warning]}
      />
      <b>{label}</b>
      <span>{detail === '' ? '\u00a0' : detail}</span>
      <span className="health-state" data-state={state ?? 'none'}>
        {value === null ? t('gauge.noValue') : state === null ? '' : t(state === 'ok' ? 'gauge.normal' : state === 'warning' ? 'gauge.high' : 'gauge.critical')}
        {measurement?.provenance === 'estimate' && ` (${t('gauge.estimate')})`}
      </span>
      {stale && <StaleMark />}
    </li>
  );
}

/**
 * Processor, memory, temperature and storage of the computer as four dials (task 410, look of the approved mockup), with the thresholds
 * the backend sends. A measurement no source provides is a dash on an empty dial, never zero. The other volumes and what uses
 * the space are in the table of values, group *Disk*.
 */
export default function ComputerHealthWidget() {
  const { t, formatNumber } = useI18n();
  const { monitor } = usePageData();
  const look = useDashboardLook();
  if (monitor.status === 'loading') return <LoadingIndicator />;
  if (monitor.status === 'error') return <ErrorBlock error={monitor.error} onRetry={monitor.reload} />;
  if (look === 'chain') return <StationBars monitor={monitor} />;
  const { measurement, stale, snapshot } = monitor;
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const number = (name: string) => liveValueOf(measurement(name));
  const cores = snapshot.measurements.filter((entry) => /^cpu\.core\d+_percent$/.test(entry.name)).length;
  const used = number('memory.used_bytes');
  const total = number('memory.total_bytes');
  const free = number('storage.volume0_available_bytes');
  const temperature = measurement('temperature.cpu_celsius');
  const throttled = number('temperature.throttled');
  return (
    <ul className="dials">
      <Dial label={t('computerHealth.cpu')} unit="%" max={100} stale={stale} measurement={measurement('cpu.usage_percent')} detail={cores > 0 ? t('dashboard.cpuCores', { count: cores }) : ''} />
      <Dial
        label={t('computerHealth.memory')}
        unit="%"
        max={100}
        stale={stale}
        measurement={measurement('memory.used_percent')}
        detail={used !== null && total !== null ? t('dashboard.memoryDetail', { used: bytes(used), total: bytes(total) }) : ''}
      />
      <Dial
        label={t('computerHealth.temperature')}
        unit="°C"
        max={Math.max(MIN_TEMPERATURE_SCALE, temperature?.thresholds?.error ?? 0)}
        stale={stale}
        measurement={temperature}
        detail={
          throttled === 1
            ? t('computerHealth.throttled')
            : temperature?.thresholds == null
              ? ''
              : t('computerHealth.warnsAt', { value: `${formatNumber(temperature.thresholds.warning)} °C` })
        }
      />
      <Dial
        label={t('computerHealth.storage')}
        unit="%"
        max={100}
        stale={stale}
        measurement={measurement('storage.volume0_used_percent')}
        detail={free === null ? '' : t('computerHealth.free', { size: bytes(free) })}
      />
    </ul>
  );
}
