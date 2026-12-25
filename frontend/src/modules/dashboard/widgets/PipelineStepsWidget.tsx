// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleCheck, CircleDashed, TriangleAlert } from 'lucide-react';

import { ErrorBlock } from '../../../components/ErrorBlock';
import { Icon } from '../../../components/Icon';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import type { TranslationKey } from '../../../i18n/catalog';
import { useI18n } from '../../../i18n/useI18n';
import { formatWithUnit } from '../../../shared/charts/historyModel';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { usePipelines } from '../../pipeline-manager/usePipelines';
import { livePacketLoss } from '../data/packetLoss';
import { usePageData } from '../data/PageData';
import { liveValueOf } from './liveValue';
import { useWidgetServices } from './services';
import { useReceiver } from './useReceiver';

type StepState = 'good' | 'bad' | 'none';
const ICONS = { good: CircleCheck, bad: TriangleAlert, none: CircleDashed } as const;

/** From this share of packets lost on the step asks for attention: one point of the health score (ADR-044 decision 7). */
const LOSS_NOTICE_PERCENT = 1;

/**
 * The way from the antenna to the stored images in seven steps (task 412, look of the approved mockup), each with its figure since the
 * pipelines started and a state that comes from the counters. A step the station says nothing about is a dash without a state.
 */
export default function PipelineStepsWidget() {
  const { t, formatNumber } = useI18n();
  const { processing } = useWidgetServices();
  const pipelines = usePipelines(processing.pipelines);
  const receiver = useReceiver().data;
  const { monitor } = usePageData();
  if (monitor.status === 'loading') return <LoadingIndicator />;
  if (monitor.status === 'error') return <ErrorBlock error={monitor.error} onRetry={monitor.reload} />;

  const value = (name: string) => liveValueOf(monitor.measurement(name));
  const count = (number: number | null) => (number === null ? '—' : formatNumber(number));
  const instances = pipelines.status === 'ready' ? pipelines.list.instances : [];
  const main = instances.find((entry) => entry.state.name === 'Running') ?? instances[0];
  const settings = receiver?.status?.settings ?? null;
  const locked = value('pipeline.locked');
  const samplesLost = value('reception.sample_loss');
  const synchronized = value('pipeline.frames_synchronized');
  const decoded = value('pipeline.frames_decoded');
  const received = value('pipeline.packets_received');
  const lost = value('pipeline.packets_lost');
  const loss = livePacketLoss(monitor.measurement);
  const files = value('pipeline.files_reconstructed');
  const decoding = value('pipeline.decoding_errors');
  const stored = value('pipeline.products_stored');
  const failures = value('pipeline.storage_failures');
  const carrier = value('pipeline.carrier_offset_hz');
  /** Good while the step has something; nothing counted says nothing. */
  const counted = (number: number | null): StepState => (number === null || number === 0 ? 'none' : 'good');

  const steps: readonly { readonly key: string; readonly state: StepState; readonly text: string; readonly note: string }[] = [
    {
      key: 'receiver', state: receiver === null ? 'none' : (samplesLost ?? 0) > 0 ? 'bad' : 'good',
      text: receiver === null ? '—' : (receiver.device.model ?? receiver.device.id),
      note: [
        settings === null ? null : t('mission.steps.rate', { rate: formatNumber(settings.sampleRateSps / 1e6, { minimumFractionDigits: 2, maximumFractionDigits: 3 }) }),
        samplesLost === null ? null : t('mission.steps.samplesLost', { count: count(samplesLost) }),
      ].filter((part) => part !== null).join(', '),
    },
    {
      key: 'demodulator', state: locked === null ? 'none' : locked === 1 ? 'good' : 'bad',
      text: locked === null ? '—' : t(locked === 1 ? 'mission.strip.locked' : 'mission.strip.notLocked'),
      note: carrier === null ? '' : t('mission.steps.carrier', { hz: formatNumber(carrier, { maximumFractionDigits: 1 }) }),
    },
    {
      key: 'sync', state: counted(synchronized), text: count(synchronized),
      note: t('mission.steps.sync', { losses: count(value('pipeline.sync_losses')), slips: count(value('pipeline.sync_slips')) }),
    },
    { key: 'correction', state: counted(decoded), text: count(decoded), note: t('mission.steps.corrected', { count: count(value('pipeline.rs_octets_corrected')) }) },
    {
      key: 'packets', state: loss === null ? 'none' : loss >= LOSS_NOTICE_PERCENT ? 'bad' : 'good',
      text: loss === null ? '—' : t('mission.steps.lost', { share: formatWithUnit(loss, 'percent', (number) => formatNumber(number, { minimumFractionDigits: 1, maximumFractionDigits: 1 })) }),
      note: received === null || lost === null ? '' : t('mission.steps.of', { count: count(lost), total: count(received + lost) }),
    },
    { key: 'files', state: counted(files), text: count(files), note: t('mission.steps.rebuilt', { count: count(decoding === null ? null : decoding + (value('pipeline.data_errors') ?? 0)) }) },
    {
      key: 'images', state: (failures ?? 0) > 0 ? 'bad' : counted(stored), text: count(stored),
      note: (failures ?? 0) > 0 ? t('mission.steps.failures', { count: count(failures) }) : t('mission.steps.discarded', { count: count(value('pipeline.images_discarded_incomplete')) }),
    },
  ];
  return (
    <>
      <WidgetHead place="suffix">{main === undefined ? t('mission.steps.about') : t('mission.steps.aboutPipeline', { pipeline: main.pipeline })}</WidgetHead>
      <ol className="pipeline-steps">
        {steps.map((step) => (
          <li key={step.key} data-state={step.state}>
            <span className="step-name">
              <Icon icon={ICONS[step.state]} />
              {t(`mission.steps.name.${step.key}` as TranslationKey)}
              {step.state !== 'none' && <span className="visually-hidden">, {t(step.state === 'good' ? 'mission.steps.good' : 'mission.steps.bad')}</span>}
            </span>
            <b>{step.text}</b>
            <small>{step.text === '—' && step.key !== 'receiver' ? '' : step.note}</small>
          </li>
        ))}
      </ol>
    </>
  );
}
