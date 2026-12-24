// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import type { Measurement, SdrDevice, SdrDeviceStatus } from '../../../api/types';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit } from '../../../shared/charts/historyModel';
import { useSeriesLabel } from '../../../shared/charts/seriesLabel';

/** The four groups of *All metrics*, in the order of the approved mockup. */
export const FIGURE_GROUPS = ['general', 'system', 'sdr', 'processing'] as const;
export type FigureGroup = (typeof FIGURE_GROUPS)[number];

export interface Figure {
  /** The measurement, or `receiver.<field>` for a setting of the receiver. */
  readonly name: string;
  readonly label: string;
  readonly value: string;
  readonly estimated: boolean;
}

const GROUP_OF_PREFIX: Readonly<Record<string, FigureGroup>> = {
  general: 'general',
  reception: 'sdr',
  pipeline: 'processing',
  chain: 'processing',
  bulletins: 'processing',
  images: 'processing',
};
/** What the receiver itself hears belongs with it, though the pipeline is what measures it. */
const SDR_NAMES: ReadonlySet<string> = new Set(['pipeline.snr_db', 'pipeline.signal_level_dbfs']);
/** First of each group, in this order; the others follow by name. */
const ORDER: readonly string[] = [
  'general.state', 'general.uptime', 'general.os', 'general.hardware_model', 'general.version',
  'cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent', 'memory.used_bytes', 'memory.available_bytes', 'memory.total_bytes', 'memory.process_bytes', 'temperature.cpu_celsius',
  'storage.volume0_used_percent', 'storage.volume0_available_bytes', 'storage.volume0_total_bytes', 'storage.data_bytes', 'storage.logs_bytes', 'storage.products_bytes', 'storage.recordings_bytes',
  'reception.sample_loss', 'pipeline.signal_level_dbfs', 'pipeline.snr_db',
  'pipeline.input_samples_per_second', 'pipeline.processing_ratio_percent', 'pipeline.packets_received', 'pipeline.packets_lost', 'pipeline.decoding_errors', 'pipeline.data_errors', 'pipeline.files_reconstructed', 'pipeline.images_received', 'pipeline.last_reception', 'pipeline.recoveries',
];
/** GOES HRIT sends 0 as the spacecraft identifier, so it tells nothing; one row per core would hide the rest. */
const LEFT_OUT = /^(pipeline\.spacecraft_id|cpu\.core\d+_percent)$/;

export function groupOf(name: string): FigureGroup {
  if (SDR_NAMES.has(name)) return 'sdr';
  return GROUP_OF_PREFIX[name.slice(0, name.indexOf('.'))] ?? 'system';
}

/** The measurements of the snapshot by group, the ones of the mockup first. */
export function groupMeasurements(measurements: readonly Measurement[]): ReadonlyMap<FigureGroup, readonly Measurement[]> {
  const rank = (name: string) => {
    const at = ORDER.indexOf(name);
    return at < 0 ? ORDER.length : at;
  };
  const groups = new Map<FigureGroup, Measurement[]>(FIGURE_GROUPS.map((group) => [group, []]));
  for (const entry of measurements) if (!LEFT_OUT.test(entry.name)) groups.get(groupOf(entry.name))?.push(entry);
  for (const list of groups.values()) list.sort((a, b) => rank(a.name) - rank(b.name) || a.name.localeCompare(b.name));
  return groups;
}

/** The settings of the receiver the station listens with, as the driver reports them; what it does not report is left out. */
function useReceiverFigures(device: SdrDevice | undefined, status: SdrDeviceStatus | null): readonly Figure[] {
  const { t, formatNumber } = useI18n();
  return useMemo(() => {
    if (device === undefined) return [];
    const row = (field: string, key: TranslationKey, value: string | null): readonly Figure[] =>
      value === null ? [] : [{ name: `receiver.${field}`, label: t(key), value, estimated: false }];
    const settings = status?.settings ?? null;
    const gain = settings?.gain;
    const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });
    const gainText =
      gain === undefined
        ? null
        : 'overallDb' in gain
          ? db(gain.overallDb)
          : 'preset' in gain
            ? `${gain.preset} ${String(gain.index)}`
            : gain.stages.map((stage) => `${stage.stage} ${stage.db === null ? String(stage.index ?? '—') : db(stage.db)}`).join(', ');
    const bias = status?.biasTee?.enabled ?? null;
    return [
      ...row('model', 'allMetrics.receiver', [device.manufacturer, device.model ?? device.id].filter((part, index, all) => part !== null && part !== '' && !(index === 0 && (all[1] ?? '').startsWith(part))).join(' ')),
      ...row('frequency', 'dashboard.sdrFrequency', settings === null ? null : t('sdr.units.hz', { value: formatNumber(settings.frequencyHz) })),
      ...row('sampleRate', 'dashboard.sdrSampleRate', settings === null ? null : t('sdr.units.sps', { value: formatNumber(settings.sampleRateSps) })),
      ...row('gain', 'dashboard.sdrGain', gainText),
      ...row('agc', 'dashboard.sdrAgc', settings?.agc === undefined ? null : (settings.agc.mode ?? t('dashboard.sdrOff'))),
      ...row('biasTee', 'sdr.form.biasTee', bias === null ? null : t(bias ? 'dashboard.sdrOn' : 'dashboard.sdrOff')),
    ];
  }, [device, status, t, formatNumber]);
}

/** Every figure of the station in four groups, written as the page writes numbers. */
export function useFigures(
  measurements: readonly Measurement[] | null,
  device: SdrDevice | undefined,
  status: SdrDeviceStatus | null,
): ReadonlyMap<FigureGroup, readonly Figure[]> {
  const { t, has, formatNumber, formatDateTime } = useI18n();
  const labelOf = useSeriesLabel();
  const receiver = useReceiverFigures(device, status);
  return useMemo(() => {
    const groups = groupMeasurements(measurements ?? []);
    const text = (entry: Measurement): string => {
      const { value } = entry;
      if (entry.provenance === 'unavailable' || value === null) return '—';
      if (typeof value === 'number') return entry.name === 'pipeline.locked' ? t(value === 0 ? 'allMetrics.no' : 'allMetrics.yes') : formatWithUnit(value, entry.unit, formatNumber);
      if (entry.name.endsWith('.state') && has(`states.${value.toLowerCase()}`)) return t(`states.${value.toLowerCase()}` as TranslationKey);
      return /^\d{4}-\d\d-\d\dT/.test(value) ? formatDateTime(new Date(value), 'utc') : value;
    };
    return new Map(
      FIGURE_GROUPS.map((group) => {
        const rows = (groups.get(group) ?? []).map((entry) => ({ name: entry.name, label: labelOf(entry.name), value: text(entry), estimated: entry.provenance === 'estimate' }));
        return [group, group === 'sdr' ? [...receiver, ...rows] : rows] as const;
      }),
    );
  }, [measurements, receiver, labelOf, t, has, formatNumber, formatDateTime]);
}
