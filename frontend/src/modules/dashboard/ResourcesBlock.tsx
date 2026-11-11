// SPDX-License-Identifier: GPL-3.0-or-later

import { formatBytes } from '../../components/bytes';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Meter } from '../../components/Meter';
import { MeasurementValue } from '../../components/MeasurementValue';
import { StaleMark, Value } from '../../components/Value';
import type { Measurement } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { useMonitor, type MonitorServices } from './useMonitor';

/** Most volumes the backend reports (`storage.volume0_*` to `storage.volume3_*`). */
const MAX_VOLUMES = 4;
/** Translation keys of the data categories, by the id in `storage.<id>_bytes`. */
const CATEGORY_KEYS: Readonly<Record<string, TranslationKey>> = {
  data: 'dashboard.storageData',
  logs: 'dashboard.storageLogs',
  backups: 'dashboard.storageBackups',
  database: 'dashboard.storageDatabase',
  recordings: 'dashboard.storageRecordings',
  products: 'dashboard.storageProducts',
};
/** Largest scale of the temperature meter, in degrees; a profile with a higher error threshold widens it. */
const MIN_TEMPERATURE_SCALE = 100;

function numeric(measurement: Measurement | undefined): number | null {
  return measurement !== undefined && measurement.provenance !== 'unavailable' && typeof measurement.value === 'number'
    ? measurement.value
    : null;
}

/**
 * CPU, memory, temperature and throttling from the monitoring (`cpu.*`, `memory.*`, `temperature.*`),
 * with the warning and error thresholds the backend sends. A measurement no source provides is
 * "—", never zero; storage is not measured yet and says so.
 */
export function ResourcesBlock({ services }: { readonly services: MonitorServices }) {
  const { t, formatNumber } = useI18n();
  const monitor = useMonitor(services);

  if (monitor.status === 'loading') return <LoadingIndicator />;
  if (monitor.status === 'error') return <ErrorBlock error={monitor.error} onRetry={monitor.reload} />;

  const { measurement, stale } = monitor;
  const cpu = measurement('cpu.usage_percent');
  const memory = measurement('memory.used_percent');
  const temperature = measurement('temperature.cpu_celsius');
  const throttled = numeric(measurement('temperature.throttled'));
  const process = numeric(measurement('cpu.process_percent'));
  const used = numeric(measurement('memory.used_bytes'));
  const total = numeric(measurement('memory.total_bytes'));
  const application = numeric(measurement('memory.process_bytes'));
  const cores = monitor.snapshot.measurements.filter((m) => /^cpu\.core\d+_percent$/.test(m.name));
  const categories = monitor.snapshot.measurements.flatMap((m) => {
    const match = /^storage\.([a-z]+)_bytes$/.exec(m.name);
    return match?.[1] === undefined ? [] : [{ id: match[1], name: m.name, measurement: m }];
  });

  const bytes = (value: number) => formatBytes(value, formatNumber);
  const scale = Math.max(MIN_TEMPERATURE_SCALE, temperature?.thresholds?.error ?? 0);

  return (
    <div className="resources">
      <Meter
        label={t('dashboard.cpu')}
        value={numeric(cpu)}
        max={100}
        unit="%"
        thresholds={cpu?.thresholds}
        estimated={cpu?.provenance === 'estimate'}
        stale={stale}
        detail={
          <>
            {t('dashboard.cpuApplication')}: <Value value={process === null ? null : Math.round(process * 10) / 10} unit="%" />
            {cores.length > 1 && (
              <>
                {' · '}
                {t('dashboard.cpuCores', { count: cores.length })}
              </>
            )}
          </>
        }
      />
      <Meter
        label={t('dashboard.memory')}
        value={numeric(memory)}
        max={100}
        unit="%"
        thresholds={memory?.thresholds}
        stale={stale}
        detail={
          used !== null && total !== null
            ? `${t('dashboard.memoryDetail', { used: bytes(used), total: bytes(total) })}${
                application === null ? '' : ` · ${t('dashboard.memoryApplication', { size: bytes(application) })}`
              }`
            : undefined
        }
      />
      <Meter
        label={t('dashboard.temperature')}
        value={numeric(temperature)}
        max={scale}
        unit="°C"
        thresholds={temperature?.thresholds}
        estimated={temperature?.provenance === 'estimate'}
        stale={stale}
        detail={
          throttled === null ? undefined : (
            <>
              {t('dashboard.throttling')}: {throttled === 1 ? t('dashboard.throttlingActive') : t('dashboard.throttlingNone')}
            </>
          )
        }
      />
      {Array.from({ length: MAX_VOLUMES }, (_, slot) => slot)
        .filter((slot) => slot === 0 || measurement(`storage.volume${String(slot)}_mount`) !== undefined)
        .map((slot) => {
          const mount = measurement(`storage.volume${String(slot)}_mount`);
          const percent = measurement(`storage.volume${String(slot)}_used_percent`);
          const available = numeric(measurement(`storage.volume${String(slot)}_available_bytes`));
          const volumeTotal = numeric(measurement(`storage.volume${String(slot)}_total_bytes`));
          const name = typeof mount?.value === 'string' ? mount.value : null;
          return (
            <Meter
              key={slot}
              label={name === null ? t('dashboard.storage') : t('dashboard.storageVolumeNamed', { mount: name })}
              value={numeric(percent)}
              max={100}
              unit="%"
              thresholds={percent?.thresholds}
              stale={stale}
              detail={
                available !== null && volumeTotal !== null
                  ? t('dashboard.storageAvailable', { available: bytes(available), total: bytes(volumeTotal) })
                  : undefined
              }
            />
          );
        })}
      {categories.length > 0 && (
        <div className="resources-wide">
          <span className="meter-label">{t('dashboard.storageUsedBy')}</span>
          <ul className="storage-categories">
            {categories.map((category) => (
              <li key={category.name}>
                <span>{t(CATEGORY_KEYS[category.id] ?? 'dashboard.storage')}</span>
                <MeasurementValue
                  measurement={category.measurement}
                  stale={stale}
                  format={bytes}
                />
              </li>
            ))}
          </ul>
        </div>
      )}
      {stale && <StaleMark />}
    </div>
  );
}
