// SPDX-License-Identifier: GPL-3.0-or-later

import { Link } from 'react-router';

import type { PipelineDetail, PipelineReason, PipelineStage, PipelineSummary, SdrDevice } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import type { I18n } from '../../i18n/context';
import { collectionPath, type FactRow, type ItemState, type SectionBlock } from '../../shared/collection';
import type { InstanceRow } from '../configuration/pipelineInstances';
import { lastErrorSummary } from './presentError';

/**
 * The Overview, Stages and History of one pipeline instance in the Pipeline Manager (task 330): what
 * the station reports, never invented. No component state.
 */

export type SectionTexts = I18n;

const DEVICE_STATE_KEYS = {
  free: 'configuration.instances.deviceState.free',
  owned: 'configuration.instances.deviceState.owned',
  error: 'configuration.instances.deviceState.error',
  disconnected: 'configuration.instances.deviceState.disconnected',
} as const satisfies Record<SdrDevice['availability']['state'], TranslationKey>;

/** Translated text of a reason: the text of its key with the stage and attempt, or its code. */
export function reasonText(reason: PipelineReason, texts: SectionTexts): string {
  return texts.has(reason.key) ? texts.t(reason.key as TranslationKey, { stage: reason.stage ?? '—', attempt: reason.attempt ?? 0 }) : reason.code;
}

/** A moment as text: the time in UTC, or the text as received when it is not a date. */
export function timeText(time: string, texts: SectionTexts): string {
  const date = new Date(time);
  return Number.isNaN(date.getTime()) ? time : texts.formatDateTime(date, 'utc');
}

/** The standard state of an instance or a stage, with its reason in words. */
export function stateOf(state: PipelineSummary['state'], texts: SectionTexts): ItemState {
  const reason = state.reason === null ? undefined : reasonText(state.reason, texts);
  if ((state.name === 'Warning' || state.name === 'Error') && reason === undefined) {
    return { name: state.name, reason: texts.t('pipelines.noReason') };
  }
  return { name: state.name, reason };
}

/** The receiver an instance reads from, as the device list reports it (`undefined` while the list is not read). */
export function receiverOf(source: string, devices: readonly SdrDevice[] | null): SdrDevice | null | undefined {
  if (devices === null) return undefined;
  return devices.find((device) => device.id === source) ?? null;
}

/** The state of the receiver in words: its availability, or *Not detected*. */
export function receiverStateText(device: SdrDevice | null | undefined, texts: SectionTexts): string {
  if (device === undefined) return texts.t('pipelines.overview.receiverUnknown');
  if (device === null) return texts.t('pipelines.overview.receiverAbsent');
  return texts.t(DEVICE_STATE_KEYS[device.availability.state]);
}

/**
 * Whether the source is not ready: the last error says so, the station's last start found no input,
 * or the receiver is not detected, has failed or is disconnected.
 */
export function sourceNotReady(summary: PipelineSummary, device: SdrDevice | null | undefined): boolean {
  if (summary.lastError?.code === 'pipeline.source_not_ready') return true;
  if (summary.state.reason?.key === 'pipelines.reason.noInput') return true;
  if (device === null) return true;
  return device !== undefined && (device.availability.state === 'error' || device.availability.state === 'disconnected');
}

/** How the instance starts, in words. */
export function startText(row: InstanceRow | null, summary: PipelineSummary | null, texts: SectionTexts): string {
  const { t } = texts;
  if (row?.passGate != null) return t('pipelines.settings.startPasses');
  const autostart = row?.autostart ?? summary?.autostart ?? false;
  return autostart ? t('pipelines.autostart') : t('pipelines.manualStart');
}

export interface OverviewInput {
  readonly name: string;
  readonly summary: PipelineSummary | null;
  readonly row: InstanceRow | null;
  readonly device: SdrDevice | null | undefined;
  /** The name of the satellite profile, when it is known. */
  readonly satelliteName: string | null;
}

/** The Overview: plugin and pipeline, receiver, satellite, start, state since, and the flow with the receiver's state. */
export function overviewBlocks(input: OverviewInput, texts: SectionTexts): SectionBlock[] {
  const { t } = texts;
  const { summary, row } = input;
  const plugin = summary?.plugin ?? row?.plugin ?? '';
  const pipeline = summary?.pipeline ?? row?.pipeline ?? '';
  const source = summary?.source ?? (row?.source?.kind === 'file' ? `file:sn:${row.source.id}` : (row?.source?.id ?? ''));
  const satellite = summary?.satellite ?? (row === null || row.satellite === '' ? null : row.satellite);
  const receiverState = receiverStateText(input.device, texts);
  const rows: FactRow[] = [
    { id: 'plugin', label: t('configuration.instances.plugin'), value: plugin === '' ? '—' : plugin, mono: true },
    { id: 'pipeline', label: t('configuration.instances.pipeline'), value: pipeline === '' ? '—' : pipeline, mono: true },
    {
      id: 'receiver',
      label: t('pipelines.settings.receiver'),
      value: source === '' ? '—' : <Link to={collectionPath('sdr-manager', source)}>{source}</Link>,
      mono: true,
      note: receiverState,
    },
    {
      id: 'satellite',
      label: t('pipelines.satellite'),
      value: satellite === null ? t('pipelines.noSatellite') : (input.satelliteName ?? satellite),
    },
    { id: 'start', label: t('pipelines.settings.start'), value: startText(row, summary, texts) },
  ];
  if (row?.passGate != null) {
    rows.push({
      id: 'margins',
      label: t('pipelines.overview.margins'),
      value: t('pipelines.overview.marginsValue', {
        start: texts.formatNumber(row.passGate.startMarginSeconds),
        stop: texts.formatNumber(row.passGate.stopMarginSeconds),
      }),
    });
  }
  if (summary === null) {
    rows.push({ id: 'state', label: t('pipelines.overview.state'), value: t('pipelines.notApplied') });
  } else {
    const state = stateOf(summary.state, texts);
    rows.push({
      id: 'state',
      label: t('pipelines.overview.state'),
      value: state.reason === undefined ? state.name : `${state.name} · ${state.reason}`,
      note: t('pipelines.since', { time: timeText(summary.state.since, texts) }),
    });
    if (summary.restartNeeded === true) {
      rows.push({ id: 'restart', label: t('pipelines.restartNeeded'), value: t('pipelines.restartNeededText') });
    }
    if (summary.lastError !== null) {
      rows.push({
        id: 'lastError',
        label: t('pipelines.lastErrorTitle'),
        value: `${summary.lastError.code}: ${summary.lastError.message}`,
        mono: true,
        note: `${lastErrorSummary(summary.lastError, texts)} · ${t('pipelines.lastErrorAt', { time: timeText(summary.lastError.time, texts) })}`,
      });
    }
  }
  return [
    {
      kind: 'facts',
      flow: [
        t('pipelines.flow.receiver', { state: receiverState }),
        t('pipelines.flow.demodulation'),
        t('pipelines.flow.decoding'),
        t('pipelines.flow.products'),
      ],
      rows,
    },
  ];
}

/** The Stages: name and version (or *not built yet*), kind and state, from the detail of the running instance. */
export function stagesBlock(stages: readonly PipelineStage[], texts: SectionTexts): SectionBlock {
  const { t } = texts;
  return {
    kind: 'stages',
    empty: t('pipelines.noStages'),
    stages: stages.map((stage) => ({
      id: stage.id,
      name:
        stage.name === null && stage.version === null
          ? t('pipelines.stageNotBuilt', { stage: stage.id })
          : t('pipelines.stageBuilt', { stage: stage.id, name: stage.name ?? '—', version: stage.version ?? '' }).trim(),
      kind: stage.kind,
      state: stage.state === null ? undefined : stateOf(stage.state, texts),
      types: stage.state === null ? t('pipelines.noStageState') : undefined,
    })),
  };
}

/** The History: the state changes of this run, newest first. */
export function historyBlock(detail: PipelineDetail, texts: SectionTexts): SectionBlock {
  const { t } = texts;
  return {
    kind: 'events',
    empty: t('pipelines.historyEmpty'),
    // Newest first by sequence: transitions of the same second keep their order.
    events: [...detail.history].sort((a, b) => b.sequence - a.sequence).map((transition) => ({
      id: String(transition.sequence),
      time: transition.time,
      state: { name: transition.next, reason: transition.reason === null ? undefined : reasonText(transition.reason, texts) },
      text: [
        t('pipelines.transition', {
          stage: transition.stage ?? t('pipelines.wholePipeline'),
          previous: transition.previous,
          next: transition.next,
        }),
        transition.reason === null ? null : reasonText(transition.reason, texts),
      ]
        .filter((part) => part !== null)
        .join(' · '),
    })),
  };
}
