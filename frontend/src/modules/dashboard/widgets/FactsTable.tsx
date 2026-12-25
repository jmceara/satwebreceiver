// SPDX-License-Identifier: GPL-3.0-or-later

import { Table2 } from 'lucide-react';
import type { ReactNode } from 'react';

import type { Measurement } from '../../../api/types';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit } from '../../../shared/charts/historyModel';
import { labelKeyOf } from '../../../shared/charts/seriesLabel';
import type { TranslationKey } from '../../../i18n/catalog';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { usePipelines } from '../../pipeline-manager/usePipelines';
import { livePacketLoss } from '../data/packetLoss';
import { usePageData } from '../data/PageData';
import { useFigures, type Figure } from './figures';
import { satelliteName } from './imageText';
import { liveValueOf } from './liveValue';
import { useWidgetServices } from './services';
import { useUptimeText } from './uptimeText';
import { useReceiver } from './useReceiver';

/** The groups of `metric-table` as style B draws them: a name and a value on each row (task 411). */
export const FACT_GROUPS = ['general', 'resources', 'receiver', 'processing', 'losses', 'disk'] as const;
export type FactGroup = (typeof FACT_GROUPS)[number];

/** The measurements of each group, in the order of the approved mockup; one the station does not provide is left out. */
const NAMES: Readonly<Record<Exclude<FactGroup, 'disk'>, readonly string[]>> = {
  general: ['general.state', 'general.uptime', 'general.os', 'general.hardware_model', 'general.version', 'memory.used_bytes', 'memory.process_bytes'],
  resources: ['cpu.usage_percent', 'cpu.process_percent', 'memory.used_percent', 'memory.used_bytes', 'memory.total_bytes', 'temperature.cpu_celsius'],
  receiver: ['reception.sample_loss', 'reception.buffer_overruns'],
  processing: ['pipeline.locked', 'pipeline.recoveries', 'pipeline.last_reception'],
  losses: [
    'pipeline.packets_lost', 'pipeline.decoding_errors', 'pipeline.vcdus_skipped', 'pipeline.images_discarded_incomplete',
    'pipeline.sync_losses', 'pipeline.sync_slips', 'pipeline.markers_with_errors', 'pipeline.products_lost',
  ],
};

const SUBTITLES: Readonly<Record<Exclude<FactGroup, 'disk'>, TranslationKey>> = {
  general: 'analytics.about.general',
  resources: 'analytics.about.resources',
  receiver: 'analytics.about.receiver',
  processing: 'analytics.about.processing',
  losses: 'analytics.about.sinceStart',
};

function Rows({ rows }: { readonly rows: readonly { readonly key: string; readonly label: ReactNode; readonly value: string }[] }) {
  return (
    <dl className="facts">
      {rows.map((row) => (
        <div key={row.key}>
          <dt>{row.label}</dt>
          <dd>{row.value}</dd>
        </div>
      ))}
    </dl>
  );
}

/** The live measurements by name, or what to show in their place. */
function useLive(): { readonly entries: readonly Measurement[] | null; readonly instead: ReactNode } {
  const { monitor } = usePageData();
  if (monitor.status === 'loading') return { entries: null, instead: <LoadingIndicator /> };
  if (monitor.status === 'error') return { entries: null, instead: <ErrorBlock error={monitor.error} onRetry={monitor.reload} /> };
  return { entries: monitor.snapshot.measurements, instead: null };
}

function None() {
  const { t } = useI18n();
  return (
    <EmptyState icon={Table2} title={t('groupTable.emptyTitle')}>
      {t('groupTable.emptyText')}
    </EmptyState>
  );
}

function useFigureRows(entries: readonly Measurement[] | null, names: readonly string[], receiver: ReturnType<typeof useReceiver>['data']): readonly Figure[] {
  const groups = useFigures(entries, receiver?.device, receiver?.status ?? null);
  const all = [...groups.values()].flat();
  return names.flatMap((name) => all.find((figure) => figure.name === name) ?? []);
}

function MeasuredFacts({ group }: { readonly group: 'general' | 'resources' | 'losses' }) {
  const { t, has, formatNumber } = useI18n();
  const { entries, instead } = useLive();
  const uptimeText = useUptimeText();
  const rows = useFigureRows(entries, NAMES[group], null);
  if (entries === null) return instead;
  if (rows.length === 0) return <None />;
  const uptime = liveValueOf(entries.find((entry) => entry.name === 'general.uptime'));
  const live = (name: string) => liveValueOf(entries.find((entry) => entry.name === name));
  const errors = [live('pipeline.decoding_errors'), live('pipeline.data_errors')] as const;
  const cores = entries.filter((entry) => /^cpu\.core\d+_percent$/.test(entry.name)).length;
  return (
    <Rows
      rows={rows.flatMap((row) => {
        if (row.name === 'general.uptime' && uptime !== null) return [{ key: row.name, label: row.label, value: uptimeText(Math.floor(uptime)) }];
        // The decoder and the data errors are one line; without one of the two the other keeps its name.
        if (row.name === 'pipeline.decoding_errors' && errors[0] !== null && errors[1] !== null) return [{ key: row.name, label: t('analytics.errors'), value: formatNumber(errors[0] + errors[1]) }];
        const stateKey = `states.${row.value.toLowerCase()}`;
        const own = { key: row.name, label: row.label, value: row.name === 'general.state' && has(stateKey) ? t(stateKey as TranslationKey) : row.value };
        return row.name === 'general.version' && group === 'general' && cores > 0 ? [own, { key: 'cores', label: t('analytics.cores'), value: formatNumber(cores) }] : [own];
      })}
    />
  );
}

function ReceiverFacts() {
  const { entries, instead } = useLive();
  const receiver = useReceiver();
  const groups = useFigures(entries, receiver.data?.device, receiver.data?.status ?? null);
  const settings = (groups.get('sdr') ?? []).filter((row) => row.name.startsWith('receiver.'));
  const measured = useFigureRows(entries, NAMES.receiver, null);
  if (entries === null) return instead;
  const rows = [...settings, ...measured];
  return rows.length === 0 ? <None /> : <Rows rows={rows.map((row) => ({ key: row.name, label: row.label, value: row.value }))} />;
}

function PipelineFacts() {
  const { t, has } = useI18n();
  const { processing } = useWidgetServices();
  const pipelines = usePipelines(processing.pipelines);
  const { entries, instead } = useLive();
  const measured = useFigureRows(entries, NAMES.processing, null);
  if (entries === null) return instead;
  const instance = pipelines.status === 'ready' ? (pipelines.list.instances.find((entry) => entry.state.name === 'Running') ?? pipelines.list.instances[0]) : undefined;
  const stateKey = instance === undefined ? '' : `states.${instance.state.name.toLowerCase()}`;
  const rows = [
    ...(instance === undefined
      ? []
      : [
          ...(instance.satellite === null ? [] : [{ key: 'satellite', label: t('analytics.satellite'), value: satelliteName(instance.satellite) }]),
          { key: 'pipeline', label: t('analytics.pipeline'), value: instance.pipeline },
          { key: 'state', label: t('analytics.pipelineState'), value: has(stateKey) ? t(stateKey as TranslationKey) : instance.state.name },
        ]),
    ...measured.map((row) => ({ key: row.name, label: row.label, value: row.value })),
  ];
  return rows.length === 0 ? <None /> : <Rows rows={rows} />;
}

function DiskFacts() {
  const { t, formatNumber } = useI18n();
  const { entries, instead } = useLive();
  const rows = useFigureRows(entries, ['storage.products_bytes', 'storage.logs_bytes', 'storage.recordings_bytes', 'storage.backups_bytes', 'storage.database_bytes'], null);
  if (entries === null) return instead;
  const bytes = (name: string) => liveValueOf(entries.find((entry) => entry.name === name));
  const text = (value: number) => formatWithUnit(value, 'bytes', formatNumber);
  const total = bytes('storage.volume0_total_bytes');
  const free = bytes('storage.volume0_available_bytes');
  const data = bytes('storage.data_bytes');
  // What is used and is not of the station: the other programs of the computer, and the space the file system reserves.
  const rest = total === null || free === null || data === null ? null : total - free - data;
  const parts =
    rest === null || rest < 0 || total === null || free === null || data === null
      ? []
      : ([
          { key: 'data', value: data, label: t(labelKeyOf('storage.data_bytes') as TranslationKey) },
          { key: 'rest', value: rest, label: t('analytics.disk.rest') },
          { key: 'free', value: free, label: t('analytics.disk.free') },
        ] as const);
  if (parts.length === 0 && rows.length === 0) return <None />;
  return (
    <>
      {total !== null && <WidgetHead place="suffix">{t('analytics.disk.total', { size: text(total) })}</WidgetHead>}
      {parts.length > 0 && (
        <div className="disk-bar" role="img" aria-label={parts.map((part) => `${part.label}: ${text(part.value)}`).join(', ')}>
          {parts.map((part) => (
            <i key={part.key} data-part={part.key} style={{ flexGrow: part.value / (total ?? 1) }} />
          ))}
        </div>
      )}
      <Rows
        rows={[
          ...parts.map((part) => ({
            key: part.key,
            value: text(part.value),
            label: (
              <>
                <i className="disk-key" data-part={part.key} aria-hidden="true" />
                {part.label}
              </>
            ),
          })),
          ...rows.map((row) => ({ key: row.name, label: row.name === 'storage.products_bytes' ? t('analytics.disk.products') : row.label, value: row.value })),
        ]}
      />
    </>
  );
}

export function FactsTable({ group }: { readonly group: FactGroup }) {
  const { t } = useI18n();
  if (group === 'disk') return <DiskFacts />;
  return (
    <>
      <WidgetHead place="suffix">{t(SUBTITLES[group])}</WidgetHead>
      {group === 'receiver' ? <ReceiverFacts /> : group === 'processing' ? <PipelineFacts /> : <MeasuredFacts group={group} />}
    </>
  );
}

/**
 * The way from the samples to the stored images, since the pipelines started (task 411). A bar is the share that passed a step, drawn
 * only where the station counts both what went in and what came out.
 */
export function ReceptionPath() {
  const { t, formatNumber } = useI18n();
  const { entries, instead } = useLive();
  if (entries === null) return instead;
  const value = (name: string) => liveValueOf(entries.find((entry) => entry.name === name));
  const percent = (share: number) => formatWithUnit(share, 'percent', formatNumber);
  const ratio = value('pipeline.processing_ratio_percent');
  const synchronized = value('pipeline.frames_synchronized');
  const decoded = value('pipeline.frames_decoded');
  const lost = value('pipeline.packets_lost');
  const received = value('pipeline.packets_received');
  const discarded = value('pipeline.images_discarded_incomplete');
  const stored = value('pipeline.products_stored');
  const failures = value('pipeline.storage_failures');
  const loss = livePacketLoss((name) => entries.find((entry) => entry.name === name));
  const decodedShare = synchronized === null || decoded === null || synchronized <= 0 ? null : Math.min(100, (100 * decoded) / synchronized);
  const storedShare = stored === null || failures === null || stored + failures <= 0 ? null : (100 * stored) / (stored + failures);
  const count = (number: number | null) => (number === null ? null : formatNumber(number));

  const steps: readonly { readonly key: string; readonly label: TranslationKey; readonly text: string | null; readonly share?: number | null; readonly bad?: boolean; readonly note?: string | null }[] = [
    { key: 'samples', label: 'analytics.path.samples', text: ratio === null ? null : percent(ratio), share: ratio === null ? null : Math.min(100, ratio) },
    { key: 'frames', label: 'analytics.path.frames', text: count(decoded), share: decodedShare, note: decodedShare === null ? null : t('analytics.path.ofFrames', { share: percent(decodedShare) }) },
    {
      key: 'packets', label: 'analytics.path.packets', text: count(received), share: loss === null ? null : 100 - loss, bad: lost !== null && lost > 0,
      note: loss === null || lost === null ? null : t('analytics.path.lostHere', { share: percent(100 - loss), count: formatNumber(lost) }),
    },
    { key: 'files', label: 'analytics.path.files', text: count(value('pipeline.files_reconstructed')) },
    { key: 'images', label: 'analytics.path.images', text: count(value('pipeline.images_received')), note: discarded === null ? null : t('analytics.path.discarded', { count: formatNumber(discarded) }) },
    { key: 'stored', label: 'analytics.path.stored', text: count(stored), share: storedShare, bad: (failures ?? 0) > 0, note: failures === null ? null : t('analytics.path.failures', { count: formatNumber(failures) }) },
  ];
  const shown = steps.filter((step) => step.text !== null);
  if (shown.length === 0) return <None />;
  return (
    <>
      <WidgetHead place="suffix">{t('analytics.about.path')}</WidgetHead>
      <ol className="reception-path">
        {shown.map((step) => (
          <li key={step.key}>
            <span>{t(step.label)}</span>
            <b>{step.text}</b>
            {step.share !== undefined && step.share !== null && (
              <span className="path-bar" data-bad={step.bad === true || undefined} aria-hidden="true">
                <i style={{ width: `${String(step.share)}%` }} />
              </span>
            )}
            {step.note !== undefined && step.note !== null && <small>{step.note}</small>}
          </li>
        ))}
      </ol>
    </>
  );
}
