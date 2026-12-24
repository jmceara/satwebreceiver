// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import type {
  SdrCapabilities,
  SdrCapabilitiesSource,
  SdrDevice,
  SdrDeviceStatus,
  SdrSampleLoss,
} from '../../api/types';
import { Value } from '../../components/Value';
import type { TranslationKey } from '../../i18n/catalog';
import type { I18n } from '../../i18n/context';
import type { Chip, EventsBlock, FactRow, ItemState, SectionBlock } from '../../shared/collection';
import { describeSet, UnsupportedValue } from '../configuration/SdrDeviceForm';
import { gainModes } from '../configuration/sdrEntry';
import { addressOf, protocolName, remoteStateOf, RemoteFacts, RemoteLive } from '../sdr/remote';
import { DeviceStateBadge } from '../sdr/SdrDeviceList';
import type { ConnectionEvent } from './connectionHistory';

export type SectionTexts = Pick<I18n, 't' | 'formatNumber'>;

/** Whether the device is open: connected, or connected and streaming. */
export function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/**
 * The state of a receiver in the list: the standard state the station reports, with the reason in
 * words (*Reconnecting: attempt 3*, *Not detected*, *Disconnected*); a source whose driver this
 * build cannot open shows the state of that driver.
 */
export function receiverState(device: SdrDevice | null, reasonText: string | null, text: SectionTexts): ItemState {
  const { t, formatNumber } = text;
  if (device === null) return { name: 'Stopped', reason: t('receivers.state.notDetected') };
  const remote = device.remote;
  const remoteState = remoteStateOf(device);
  if (remote != null && remoteState === 'cannotOpen') return { name: remote.driverState, reason: reasonText ?? undefined };
  if (remoteState === 'reconnecting') {
    return { name: 'Warning', reason: t('receivers.state.reconnecting', { attempt: formatNumber(remote?.attempt ?? 0) }) };
  }
  const { availability } = device;
  if (!device.detected && remote == null) return { name: 'Stopped', reason: t('receivers.state.notDetected') };
  if (availability.state === 'disconnected' || availability.standardState === null) {
    return { name: 'Stopped', reason: t('sdr.state.disconnected') };
  }
  if (availability.standardState === 'Warning' || availability.standardState === 'Error') {
    return { name: availability.standardState, reason: reasonText ?? t('sdr.reason.unknown') };
  }
  return { name: availability.standardState };
}

function lossText(entry: SdrSampleLoss, { t, formatNumber }: SectionTexts): string {
  const origin = t(`sdrManager.status.loss.${entry.origin}` as TranslationKey);
  return entry.origin === 'notObservable'
    ? origin
    : t('sdrManager.status.lossCount', { origin, events: formatNumber(entry.events), samples: formatNumber(entry.samples) });
}

interface OverviewInput {
  readonly device: SdrDevice;
  /** `null` while it is read, or when it could not be. */
  readonly status: SdrDeviceStatus | null;
  /** The time of the last search, already formatted; `null` before the first one. */
  readonly lastScan: string | null;
}

/** The Overview of a listed receiver: driver, where it is, the receiver behind the address, who uses it, its live values and the last search. */
export function overviewBlocks({ device, status, lastScan }: OverviewInput, text: SectionTexts): SectionBlock[] {
  const { t } = text;
  const open = isOpen(device);
  const owner = device.availability.owner;
  const temperature = status?.temperature;
  const loss = status?.sampleLoss;
  const rows: FactRow[] = [
    { id: 'state', label: t('sdrManager.status.state'), value: <DeviceStateBadge device={device} /> },
    { id: 'driver', label: t('sdr.card.driver'), value: device.driver, mono: true },
    {
      id: 'connection',
      label: t('receivers.fact.connection'),
      value: device.remote == null ? t('receivers.connection.local') : <RemoteFacts device={device} status={status} />,
    },
  ];
  if (device.remote == null) {
    rows.push({
      id: 'serial',
      label: t('sdrManager.status.serial'),
      value: device.serial === null ? t('sdr.card.noSerial') : device.serial,
      mono: device.serial !== null,
    });
  }
  rows.push(
    {
      id: 'manufacturer',
      label: t('sdrManager.status.manufacturer'),
      value: device.manufacturer === null || device.manufacturer === '' ? <Value value={null} /> : device.manufacturer,
    },
    { id: 'firmware', label: t('sdrManager.status.firmware'), value: device.firmware ?? <Value value={null} /> },
    { id: 'owner', label: t('sdrManager.status.owner'), value: owner === null ? t('sdrManager.status.noOwner') : owner.pipeline },
    {
      id: 'temperature',
      label: t('sdrManager.status.temperature'),
      value:
        !open || status === null ? (
          <Value value={null} />
        ) : temperature === undefined || temperature.supported === false ? (
          <UnsupportedValue id="sdrm-temperature-unsupported" />
        ) : (
          <Value value={temperature.valueC} unit="°C" />
        ),
    },
    {
      id: 'loss',
      label: t('sdrManager.status.sampleLoss'),
      value:
        !open || status === null ? (
          <Value value={null} />
        ) : loss === null || loss === undefined ? (
          <UnsupportedValue id="sdrm-loss-unsupported" />
        ) : (
          <span className="detail-lines">
            {loss.map((entry) => (
              <span key={entry.origin}>{lossText(entry, text)}</span>
            ))}
          </span>
        ),
    },
    {
      id: 'lastError',
      label: t('receivers.fact.lastFailure'),
      value: status?.lastError == null ? <Value value={null} /> : <span lang="en">{status.lastError.message}</span>,
    },
    { id: 'lastScan', label: t('receivers.fact.lastSearch'), value: lastScan ?? t('sdr.detected.neverScanned') },
  );
  const blocks: SectionBlock[] = [{ kind: 'facts', rows }];
  if (status !== null && device.remote != null) {
    blocks.push({ kind: 'live', content: <RemoteLive device={device} status={status} /> });
  }
  return blocks;
}

/** The Overview of a configured receiver the list does not have: what the configuration says of it. */
export function unlistedOverview(
  id: string,
  remote: { readonly protocol: string; readonly host: string; readonly port: string } | null,
  lastScan: string | null,
  text: SectionTexts,
): SectionBlock[] {
  const { t } = text;
  const rows: FactRow[] = [
    { id: 'state', label: t('sdrManager.status.state'), value: t('receivers.state.notDetected') },
    { id: 'id', label: t('receivers.fact.identifier'), value: id, mono: true },
    {
      id: 'connection',
      label: t('receivers.fact.connection'),
      value: remote === null ? t('receivers.connection.local') : protocolName(remote.protocol),
    },
  ];
  if (remote !== null) {
    rows.push({ id: 'address', label: t('sdr.remote.address'), value: addressOf(remote.host, Number(remote.port) || 0), mono: true });
  }
  rows.push({ id: 'lastScan', label: t('receivers.fact.lastSearch'), value: lastScan ?? t('sdr.detected.neverScanned') });
  return [{ kind: 'text', text: t('receivers.notDetectedText') }, { kind: 'facts', rows }];
}

/** The Capabilities of a receiver: where they come from, the accepted values, and the features it has and lacks. */
export function capabilityBlocks(capabilities: SdrCapabilities, source: SdrCapabilitiesSource, text: SectionTexts): SectionBlock[] {
  const { t, formatNumber } = text;
  const hz = (value: number) => t('sdr.units.hz', { value: formatNumber(value) });
  const rate = (value: number) => t('sdr.units.sps', { value: formatNumber(value) });
  const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });
  const { gain, biasTee } = capabilities;
  const hasGain = gainModes(gain).length > 0;
  const gainLines: string[] = [
    ...(gain.overall === null ? [] : [t('sdrManager.capabilities.overall', { values: describeSet(gain.overall, db) })]),
    ...gain.stages.map((stage) =>
      stage.scale.kind === 'decibels'
        ? t('sdrManager.capabilities.stageDb', { stage: stage.name, values: describeSet(stage.scale.values, db) })
        : t('sdrManager.capabilities.stageIndex', { stage: stage.name, max: formatNumber(stage.scale.max) }),
    ),
    ...gain.presets.map((preset) => t('sdrManager.capabilities.preset', { preset: preset.name, max: formatNumber(preset.maxIndex) })),
  ];
  const lines = (values: readonly ReactNode[]) => (
    <span className="detail-lines">
      {values.map((value, index) => (
        <span key={index}>{value}</span>
      ))}
    </span>
  );
  const features: { readonly label: string; readonly supported: boolean }[] = [
    { label: t('sdr.form.bandwidth'), supported: capabilities.bandwidths !== null },
    { label: t('sdr.form.gain'), supported: hasGain },
    { label: t('sdr.form.agc'), supported: capabilities.agcModes.length > 0 },
    { label: t('sdr.form.biasTee'), supported: biasTee.supported },
    { label: t('sdrManager.capabilities.temperatureSensor'), supported: capabilities.temperatureSensor },
  ];
  const chips = (supported: boolean): Chip[] =>
    features.filter((feature) => feature.supported === supported).map((feature) => ({ label: feature.label, unsupported: !supported }));
  const biasFacts: ReactNode[] = biasTee.supported
    ? [
        t('sdrManager.capabilities.biasSupported'),
        ...(biasTee.voltageMv === null ? [] : [t('sdr.form.biasVoltage', { volts: formatNumber(biasTee.voltageMv / 1000) })]),
        ...(biasTee.maxCurrentMa === null ? [] : [t('sdr.form.biasCurrent', { milliamps: formatNumber(biasTee.maxCurrentMa) })]),
        biasTee.readback === true ? t('sdr.form.biasReadback') : t('sdr.form.biasCommanded'),
        ...biasTee.limitations.map((limit) => <span lang="en">{limit}</span>),
      ]
    : [];
  return [
    { kind: 'text', text: t(`sdrManager.capabilities.source.${source}` as TranslationKey) },
    {
      kind: 'chips',
      groups: [
        { id: 'supported', label: t('receivers.capabilities.supported'), chips: chips(true), empty: t('receivers.capabilities.none') },
        { id: 'unsupported', label: t('receivers.capabilities.unsupported'), chips: chips(false), empty: t('receivers.capabilities.none') },
      ],
    },
    {
      kind: 'facts',
      rows: [
        { id: 'frequency', label: t('sdr.form.frequency'), value: describeSet(capabilities.frequencies, hz) },
        { id: 'sampleRate', label: t('sdr.form.sampleRate'), value: describeSet(capabilities.sampleRates, rate) },
        {
          id: 'bandwidth',
          label: t('sdr.form.bandwidth'),
          value: capabilities.bandwidths === null ? <UnsupportedValue id="sdrm-cap-bandwidth" /> : describeSet(capabilities.bandwidths, hz),
        },
        { id: 'gain', label: t('sdr.form.gain'), value: hasGain ? lines(gainLines) : <UnsupportedValue id="sdrm-cap-gain" /> },
        {
          id: 'agc',
          label: t('sdr.form.agc'),
          value: capabilities.agcModes.length === 0 ? <UnsupportedValue id="sdrm-cap-agc" /> : capabilities.agcModes.join(', '),
        },
        { id: 'bias', label: t('sdr.form.biasTee'), value: biasTee.supported ? lines(biasFacts) : <UnsupportedValue id="sdrm-cap-bias" /> },
        {
          id: 'formats',
          label: t('sdr.form.format'),
          value: capabilities.formats
            .map((format) =>
              format.resolutionBits === null ? format.format : t('sdr.form.formatBits', { format: format.format, bits: format.resolutionBits }),
            )
            .join(', '),
        },
        {
          id: 'temperature',
          label: t('sdrManager.capabilities.temperatureSensor'),
          value: capabilities.temperatureSensor ? t('sdrManager.capabilities.present') : <UnsupportedValue id="sdrm-cap-temperature" />,
        },
        { id: 'revision', label: t('receivers.fact.revision'), value: String(capabilities.revision), mono: true },
      ],
    },
  ];
}

/** The History of a receiver: the connection changes seen while the screen is open. */
export function historyBlock(events: readonly ConnectionEvent[], text: SectionTexts): EventsBlock {
  const { t, formatNumber } = text;
  return {
    kind: 'events',
    events: events.map((event) => {
      const { moment } = event;
      const words =
        moment.lifecycle === 'notDetected'
          ? t('receivers.state.notDetected')
          : moment.lifecycle === 'reconnecting'
            ? t('receivers.state.reconnecting', { attempt: formatNumber(moment.attempt) })
            : t('receivers.history.lifecycle', { lifecycle: moment.lifecycle });
      const state: ItemState =
        moment.state === null
          ? { name: 'Stopped' }
          : moment.state === 'Warning' || moment.state === 'Error'
            ? { name: moment.state, reason: moment.reason ?? '' }
            : { name: moment.state };
      return {
        id: event.id,
        time: event.time,
        state,
        text: moment.reason === null ? words : `${words} (${moment.reason})`,
      };
    }),
    empty: t('receivers.history.empty'),
  };
}
