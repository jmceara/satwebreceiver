// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';
import { Link } from 'react-router';

import type { Measurement } from '../../api/types';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { MeasurementValue } from '../../components/MeasurementValue';
import { StatGrid, StatTile } from '../../components/StatTile';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { PipelineStateBadge } from '../pipeline-manager/PipelineState';
import { usePipelines, type PipelineListServices } from '../pipeline-manager/usePipelines';
import { useMonitor, type MonitorServices } from './useMonitor';

/** What the block needs from the application. */
export interface ProcessingServices {
  readonly pipelines: PipelineListServices;
  readonly monitor: MonitorServices;
}

/**
 * The fields of the requirement, by the `pipeline.*` measurement that carries each one, in display
 * order. The names are the generic counters every plugin may declare (docs/modules/swr-monitor.md);
 * nothing here knows a protocol.
 */
const FIELDS: readonly (readonly [string, TranslationKey])[] = [
  ['pipeline.input_samples_per_second', 'dashboard.processingRate'],
  ['pipeline.processing_ratio_percent', 'dashboard.processingRatio'],
  ['pipeline.latency_ms', 'dashboard.processingLatency'],
  ['pipeline.packets_received', 'dashboard.packetsReceived'],
  ['pipeline.packets_lost', 'dashboard.packetsLost'],
  ['pipeline.decoding_errors', 'dashboard.decodingErrors'],
  ['pipeline.files_reconstructed', 'dashboard.filesReconstructed'],
  ['pipeline.images_received', 'dashboard.imagesReceived'],
  ['pipeline.last_reception', 'dashboard.lastReception'],
  ['pipeline.data_errors', 'dashboard.dataErrors'],
  ['pipeline.recoveries', 'dashboard.recoveries'],
];
const FIELD_NAMES = new Set(FIELDS.map(([name]) => name));
/**
 * What a plugin drops on purpose because its kind is not kept (task 255, `storage.keepOnlyImages`):
 * one tile with their sum, never shown as a failure.
 */
const SKIPPED_PREFIX = 'pipeline.products_skipped.';
const VCDUS_SKIPPED = 'pipeline.vcdus_skipped';
/** Spacecraft identifier of the frames: GOES HRIT sends 0, so it tells nothing; it stays in the API and the logs only. */
const SPACECRAFT_ID = 'pipeline.spacecraft_id';
/** Images discarded for arriving incomplete (task 256, `images.discardIncomplete`): not a failure. */
const IMAGES_DISCARDED_INCOMPLETE = 'pipeline.images_discarded_incomplete';

/** The tone a measurement takes from the thresholds it declares. */
function toneOf(measurement: Measurement): 'info' | 'attention' | 'error' {
  const { value, thresholds } = measurement;
  if (thresholds === null || typeof value !== 'number' || measurement.provenance === 'unavailable') return 'info';
  if (value >= thresholds.error) return 'error';
  return value >= thresholds.warning ? 'attention' : 'info';
}

/**
 * Processing information: the instances (satellite, pipeline, state) from the pipeline manager's
 * resource and channel, and the `pipeline.*` measurements of the monitoring. The measurements add up
 * every pipeline (the backend publishes no per-instance counters yet), and the block says so. Any
 * other `pipeline.*` measurement is shown generically with its own unit and thresholds. A value no
 * source provides is "—", never zero.
 */
export function ProcessingBlock({ services }: { readonly services: ProcessingServices }) {
  const { t } = useI18n();
  const pipelines = usePipelines(services.pipelines);
  const monitor = useMonitor(services.monitor);
  const [selected, setSelected] = useState<string | null>(null);

  if (pipelines.status === 'loading' || monitor.status === 'loading') return <LoadingIndicator />;
  if (pipelines.status === 'error') return <ErrorBlock error={pipelines.error} onRetry={pipelines.reload} />;
  if (monitor.status === 'error') return <ErrorBlock error={monitor.error} onRetry={monitor.reload} />;

  const manager = <Link to="/pipeline-manager">{t('dashboard.processingManager')}</Link>;
  const quality = <Link to="/reception-quality">{t('dashboard.qualityHistory')}</Link>;
  const { instances } = pipelines.list;
  const instance = instances.find((candidate) => candidate.name === selected) ?? instances[0];
  if (instance === undefined) {
    return (
      <p>
        {t('dashboard.processingNone')} {manager}
      </p>
    );
  }

  const { stale } = monitor;
  const all = monitor.snapshot.measurements.filter((m) => m.name.startsWith('pipeline.'));
  const skipped = all.filter((m) => m.name.startsWith(SKIPPED_PREFIX) && typeof m.value === 'number');
  const notStored = skipped.reduce((sum, m) => sum + (typeof m.value === 'number' ? m.value : 0), 0);
  const vcdusSkipped = all.find((m) => m.name === VCDUS_SKIPPED);
  const discardedIncomplete = all.find((m) => m.name === IMAGES_DISCARDED_INCOMPLETE);
  const extra = all.filter(
    (m) =>
      !FIELD_NAMES.has(m.name) &&
      m.name !== 'pipeline.running' &&
      !m.name.startsWith(SKIPPED_PREFIX) &&
      m.name !== VCDUS_SKIPPED &&
      m.name !== SPACECRAFT_ID &&
      m.name !== IMAGES_DISCARDED_INCOMPLETE,
  );

  return (
    <div className="processing">
      {instances.length > 1 && (
        <label>
          {t('dashboard.processingInstance')}{' '}
          <select
            value={instance.name}
            onChange={(event) => {
              setSelected(event.target.value);
            }}
          >
            {instances.map((candidate) => (
              <option key={candidate.name} value={candidate.name}>
                {candidate.name}
              </option>
            ))}
          </select>
        </label>
      )}
      <StatGrid>
        <StatTile label={t('dashboard.processingSatellite')} tone="info">
          {instance.satellite ?? '—'}
        </StatTile>
        <StatTile label={t('dashboard.processingPipeline')} tone="info">
          {instance.plugin} / {instance.pipeline}
        </StatTile>
        <StatTile label={t('dashboard.processingState')} tone="info">
          <PipelineStateBadge state={instance.state} />
        </StatTile>
        {FIELDS.map(([name, key]) => {
          const found = all.find((m) => m.name === name);
          return (
            <StatTile key={name} label={t(key)} tone={found === undefined ? 'info' : toneOf(found)}>
              {found === undefined ? '—' : <MeasurementValue measurement={found} stale={stale} />}
            </StatTile>
          );
        })}
        {skipped.length > 0 && (
          <StatTile label={t('dashboard.notStored')} tone="info">
            <span title={t('dashboard.notStoredHelp')}>{notStored}</span>
          </StatTile>
        )}
        {vcdusSkipped !== undefined && (
          <StatTile label={t('dashboard.vcdusSkipped')} tone="info">
            <MeasurementValue measurement={vcdusSkipped} stale={stale} />
          </StatTile>
        )}
        {discardedIncomplete !== undefined && typeof discardedIncomplete.value === 'number' && (
          <StatTile label={t('dashboard.imagesDiscardedIncomplete')} tone="info">
            <span title={t('dashboard.imagesDiscardedIncompleteHelp')}>
              <MeasurementValue measurement={discardedIncomplete} stale={stale} />
            </span>
          </StatTile>
        )}
        {extra.map((m) => (
          <StatTile key={m.name} label={m.name.slice('pipeline.'.length).replaceAll('_', ' ')} tone={toneOf(m)}>
            <MeasurementValue measurement={m} stale={stale} />
          </StatTile>
        ))}
      </StatGrid>
      <p>
        {instances.length > 1 ? t('dashboard.processingAggregate') : t('dashboard.processingCounters')} {manager} {quality}
      </p>
    </div>
  );
}
