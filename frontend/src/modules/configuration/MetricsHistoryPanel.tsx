// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';

import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import { MetricsSeriesChoice, type MetricsSeriesApi } from './MetricsSeriesChoice';
import type { EntriesJson } from './sdrEntry';

/** Limits of `monitoring.metricsHistory` (ADR-044 decision 5); the station checks them again. */
export const MIN_FLUSH_MINUTES = 5;
export const MAX_FLUSH_MINUTES = 1440;
export const MIN_KEEP_DAYS = 1;
export const MAX_KEEP_DAYS = 7;
const DEFAULT_FLUSH_MINUTES = 10;
const DEFAULT_KEEP_DAYS = 7;

/** Series the store keeps at most, and the bytes one minute of one series takes in the files: calculated, not measured. */
const MAX_SERIES = 96;
const BYTES_PER_SERIES_MINUTE = 24;
/** Names of the series repeated in each write (a frame), in bytes. */
const FRAME_OVERHEAD_BYTES = 2_500;

function whole(text: string, minimum: number, maximum: number): number | null {
  if (!/^\d{1,4}$/.test(text.trim())) return null;
  const value = Number(text.trim());
  return value >= minimum && value <= maximum ? value : null;
}

/** Writes and megabytes a day that an interval costs the SD card, for the most series: a calculation (see the ADR). */
export function writeRate(flushMinutes: number): { readonly writesPerDay: number; readonly megabytesPerDay: number } {
  const writesPerDay = 1440 / flushMinutes;
  const bytes = 1440 * MAX_SERIES * BYTES_PER_SERIES_MINUTE + writesPerDay * FRAME_OVERHEAD_BYTES;
  return { writesPerDay, megabytesPerDay: bytes / 1_000_000 };
}

interface MetricsHistoryPanelProps {
  readonly api: MetricsSeriesApi;
  readonly value: EntriesJson;
  readonly onChange: (value: EntriesJson) => void;
  readonly error: string | undefined;
}

/**
 * The time series of the metrics (task 406): kept in memory, written to the SD card only after the interval chosen here,
 * and for the days chosen here. The numbers are held as typed; the form reads them when it saves.
 */
export function MetricsHistoryPanel({ api, value, onChange, error }: MetricsHistoryPanelProps) {
  const { t, formatNumber } = useI18n();
  const headingId = useId();
  const enabled = value['enabled'] !== false;
  const flushText = typeof value['flushMinutes'] === 'string' ? value['flushMinutes'] : String(DEFAULT_FLUSH_MINUTES);
  const keepText = typeof value['keepDays'] === 'string' ? value['keepDays'] : String(DEFAULT_KEEP_DAYS);
  const flush = whole(flushText, MIN_FLUSH_MINUTES, MAX_FLUSH_MINUTES);
  const keep = whole(keepText, MIN_KEEP_DAYS, MAX_KEEP_DAYS);
  const patch = (changes: Record<string, unknown>) => {
    onChange({ ...value, ...changes });
  };
  const series = Array.isArray(value['series']) ? value['series'].filter((name): name is string => typeof name === 'string') : undefined;
  const chooseSeries = (names: readonly string[] | undefined) => {
    // Without the key the station chooses.
    const rest = Object.fromEntries(Object.entries(value).filter(([key]) => key !== 'series')) as EntriesJson;
    onChange(names === undefined ? rest : ({ ...rest, series: names }));
  };
  const rate = flush === null ? null : writeRate(flush);
  return (
    <section className="metrics-history-panel" aria-labelledby={headingId}>
      <h3 id={headingId}>{t('metricsHistory.title')}</h3>
      <p className="field-help">{t('metricsHistory.intro')}</p>
      <FormGrid>
        <div className="field field-full">
          <Switch
            label={t('metricsHistory.enabled')}
            help={t('metricsHistory.enabledHelp')}
            checked={enabled}
            onChange={(event) => {
              patch({ enabled: event.target.checked });
            }}
          />
        </div>
        <Field
          label={t('metricsHistory.flushMinutes')}
          help={t('metricsHistory.flushMinutesHelp', { minimum: MIN_FLUSH_MINUTES, maximum: MAX_FLUSH_MINUTES })}
          error={flush === null ? t('metricsHistory.invalid') : error}
        >
          {(control) => (
            <Input
              {...control}
              inputMode="numeric"
              value={flushText}
              onChange={(event) => {
                patch({ flushMinutes: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('metricsHistory.keepDays')}
          help={t('metricsHistory.keepDaysHelp', { minimum: MIN_KEEP_DAYS, maximum: MAX_KEEP_DAYS })}
          error={keep === null ? t('metricsHistory.invalid') : undefined}
        >
          {(control) => (
            <Input
              {...control}
              inputMode="numeric"
              value={keepText}
              onChange={(event) => {
                patch({ keepDays: event.target.value });
              }}
            />
          )}
        </Field>
      </FormGrid>
      {rate !== null && (
        <p className="field-help">
          {t('metricsHistory.rate', {
            writes: formatNumber(rate.writesPerDay, { maximumFractionDigits: 1 }),
            megabytes: formatNumber(rate.megabytesPerDay, { maximumFractionDigits: 1 }),
            minutes: flush ?? 0,
          })}
        </p>
      )}
      <p className="field-help">{t('metricsHistory.crash', { minutes: flush ?? DEFAULT_FLUSH_MINUTES })}</p>
      <MetricsSeriesChoice api={api} value={series} onChange={chooseSeries} />
    </section>
  );
}
