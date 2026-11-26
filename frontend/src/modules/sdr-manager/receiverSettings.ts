// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The receiver dialog of task 295 as the Settings section of a receiver (task 327, ADR-038
 * decisions 5 and 6): every field of the dialog in exactly one group (connection, reception,
 * calibration), its mode from the registry, the help and recommendations of task 296, and the
 * save that turns the changed fields back into the entry of `sdr.devices` and the row of
 * `sdr.remoteSources`. Pure: no component state and no JSX.
 */

import type { SdrCapabilities, SdrValueSet } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import type { I18n } from '../../i18n/context';
import type { ReceiverNeeds } from '../configuration/receiverAdvice';
import { describeSet } from '../configuration/SdrDeviceForm';
import { suggestedRate } from '../configuration/receiverAdvice';
import {
  DEFAULT_PORTS,
  REMOTE_PROTOCOLS,
  SPYSERVER_FORMATS,
  parsePort,
  parseSeconds,
  rowProblem,
  rowsToJson,
  type RemoteRowReason,
  type RemoteSourceRow,
} from '../configuration/remoteSources';
import {
  defaultGain,
  defaultReceiver,
  entryFromJson,
  entryIsComplete,
  entryToJson,
  gainModes,
  setAccepts,
  setMaximum,
  setMinimum,
  setStep,
  settingValue,
  type EntriesJson,
  type EntryDraft,
  type GainDraft,
  type GainMode,
  type ReceiverDraft,
} from '../configuration/sdrEntry';
import { protocolName } from '../sdr/remote';
import { RECEIVER_SETTING_MODES, type ReceiverSettingId } from '../../shared/interfaceMode';
import type { SettingControl, SettingField, SettingsGroup, SettingValue } from '../../shared/collection';

export type ReceiverTexts = Pick<I18n, 't' | 'formatNumber'>;

const MIN_INTERVAL_MS = 100;
const MAX_INTERVAL_MS = 600_000;

/** The option names of the fields: `device:<path in the entry>` and `remote:<field of the row>`. */
const DEVICE = 'device:';
const REMOTE = 'remote:';
const REMEMBER = `${DEVICE}settings`;
const GAIN_MODE = `${DEVICE}settings.gain.mode`;
const BANDWIDTH_MODE = `${DEVICE}settings.bandwidthMode`;
const REMOTE_PROTOCOL = `${REMOTE}protocol`;
const REMOTE_RECONNECT = `${REMOTE}reconnectEnabled`;
const DEVICE_RECONNECT = `${DEVICE}reconnect.enabled`;
const STAGE = `${DEVICE}settings.gain.stages.`;
const DEVICE_SETTING = `${DEVICE}settings.deviceSettings.`;

/** The fields of a remote row the controls hold as text. */
type RowText = 'name' | 'protocol' | 'host' | 'port' | 'format' | 'connectTimeoutS' | 'inactivityTimeoutS' | 'initialIntervalS' | 'maxIntervalS';

/** What the Settings section of one receiver is built from. */
export interface ReceiverSettingsInput {
  readonly deviceId: string;
  /** `sdr.devices` as stored. */
  readonly entries: EntriesJson;
  /** `sdr.remoteSources` as stored. */
  readonly remotes: readonly RemoteSourceRow[];
  /** The index of the receiver's source in `remotes`, `-1` for a receiver that is not a remote source. */
  readonly remoteIndex: number;
  /** The capabilities of the receiver; `null` while they are not known (the receiver settings wait for them). */
  readonly capabilities: SdrCapabilities | null;
  /** What the receptions that use the receiver need (task 296); `null` while it is read. */
  readonly needs: ReceiverNeeds | null;
}

interface ReceiverModel {
  readonly entry: EntryDraft;
  readonly row: RemoteSourceRow | null;
  /** The receiver settings the fields show: the stored ones, or the ones *Apply these settings* would start from. */
  readonly receiver: ReceiverDraft | null;
}

function isRecord(value: unknown): value is Record<string, unknown> {
  return typeof value === 'object' && value !== null && !Array.isArray(value);
}

function modeOf(id: ReceiverSettingId) {
  return RECEIVER_SETTING_MODES[id];
}

/** A value fixed by the driver, or a setting the receiver does not have: one choice, drawn as a fact. */
function fact(label: string): SettingControl {
  return { type: 'choice', choices: [{ value: '', label }] };
}

/** A numeric value the receiver accepts as a choice (a list) or a number checked against its ranges. */
function setControl(
  set: SdrValueSet,
  show: (value: number) => string,
  first: { readonly value: string; readonly label: string } | null,
  unit?: string,
): SettingControl {
  if (set.kind === 'list') {
    return {
      type: 'choice',
      choices: [...(first === null ? [] : [first]), ...set.values.map((value) => ({ value: String(value), label: show(value) }))],
    };
  }
  return {
    type: 'number',
    unit,
    min: setMinimum(set) ?? undefined,
    max: setMaximum(set) ?? undefined,
    step: setStep(set) ?? undefined,
  };
}

/** The receiver settings the fields stand for when none are stored: the ones *Apply* would start from. */
function receiverOf(entry: EntryDraft, capabilities: SdrCapabilities | null): ReceiverDraft | null {
  if (entry.settings !== null) return entry.settings;
  return capabilities === null ? null : defaultReceiver(capabilities);
}

function modelOf(input: ReceiverSettingsInput): ReceiverModel {
  const entry = entryFromJson(input.entries[input.deviceId]);
  const row = input.remoteIndex >= 0 ? (input.remotes[input.remoteIndex] ?? null) : null;
  return { entry, row, receiver: receiverOf(entry, input.capabilities) };
}

/** The gain of a mode the fields show: the stored one when it is of that mode, else the receiver's lowest values. */
function gainOf(receiver: ReceiverDraft, capabilities: SdrCapabilities, mode: GainMode): GainDraft {
  return receiver.gain.mode === mode ? receiver.gain : defaultGain(capabilities.gain, mode);
}

function numberOr(value: number | null, fallback: SettingValue = ''): SettingValue {
  return value === null ? fallback : value;
}

/**
 * The groups of the Settings section of a receiver: *Connection* (the remote connection, starting
 * and reconnecting), *Reception* (the receiver settings and the Bias-T) and *Calibration* (the
 * settings particular to the model). A group with no field is left out.
 */
export function receiverSettingsGroups(
  input: ReceiverSettingsInput,
  text: ReceiverTexts,
): SettingsGroup[] {
  const { t, formatNumber } = text;
  const { entry, row, receiver } = modelOf(input);
  const caps = input.capabilities;
  const hz = (value: number) => t('sdr.units.hz', { value: formatNumber(value) });
  const rate = (value: number) => t('sdr.units.sps', { value: formatNumber(value) });
  const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });
  const megaRate = (value: number) => t('sdr.advice.msps', { value: formatNumber(value / 1e6, { maximumFractionDigits: 3 }) });
  const megaHz = (value: number) => t('sdr.advice.mhz', { value: formatNumber(value / 1e6, { maximumFractionDigits: 3 }) });
  const required = t('sdr.form.valueRequired');
  const field = (id: ReceiverSettingId, option: string, rest: Omit<SettingField, 'key' | 'option' | 'mode'>): SettingField => ({
    key: `sdr.receiver.${id}`,
    option,
    mode: modeOf(id),
    ...rest,
  });
  const whenRemembered = { option: REMEMBER, values: [true] } as const;

  // Connection: where a remote source is, then starting and reconnecting.
  const connection: SettingField[] = [];
  if (row !== null) {
    const seconds = (id: ReceiverSettingId, key: RowText, label: TranslationKey, help: TranslationKey, shownWhen?: SettingField['shownWhen']) =>
      field(id, `${REMOTE}${key}`, {
        label: t(label),
        help: t(help),
        control: { type: 'number', unit: 's', min: 0 },
        value: parseSeconds(row[key]) === null ? row[key] : (parseSeconds(row[key]) ?? 0) / 1000,
        check: (value) => (parseSeconds(String(value)) === null ? t('configuration.parse.badSeconds') : undefined),
        shownWhen,
      });
    const known = (REMOTE_PROTOCOLS as readonly string[]).includes(row.protocol);
    connection.push(
      field('remoteName', `${REMOTE}name`, {
        label: t('configuration.remote.name'),
        help: t('configuration.remote.nameHelp'),
        control: { type: 'text', maxLength: 64 },
        value: row.name,
        check: (value) => (String(value).trim() === '' ? t('configuration.parse.missingSourceName') : undefined),
      }),
      field('remoteId', `${REMOTE}id`, {
        label: t('configuration.remote.id'),
        help: t('configuration.remote.idFixed'),
        control: { type: 'choice', choices: [{ value: row.id, label: row.id }] },
        value: row.id,
      }),
      field('remoteProtocol', REMOTE_PROTOCOL, {
        label: t('configuration.remote.protocol'),
        help: `${t('configuration.remote.protocolHelp')} ${input.entries[input.deviceId] === undefined ? '' : t('configuration.receivers.protocolChanged')}`.trim(),
        control: {
          type: 'choice',
          choices: [
            ...(known ? [] : [{ value: row.protocol, label: row.protocol }]),
            ...REMOTE_PROTOCOLS.map((protocol) => ({ value: protocol, label: protocolName(protocol) })),
          ],
        },
        value: row.protocol,
      }),
      field('remoteHost', `${REMOTE}host`, {
        label: t('configuration.remote.host'),
        help: t('configuration.remote.hostHelp'),
        control: { type: 'text' },
        value: row.host,
        check: (value) => (String(value).trim() === '' ? t('configuration.parse.missingHost') : undefined),
      }),
      field('remotePort', `${REMOTE}port`, {
        label: t('configuration.remote.port'),
        help: t('configuration.remote.portHelp'),
        control: { type: 'number', min: 1, max: 65535, step: 1 },
        value: parsePort(row.port) ?? row.port,
        check: (value) => (parsePort(String(value)) === null ? t('configuration.parse.badPort') : undefined),
      }),
      field('remoteFormat', `${REMOTE}format`, {
        label: t('configuration.remote.format'),
        help: t('configuration.remote.formatHelp'),
        control: {
          type: 'choice',
          choices: [
            ...((SPYSERVER_FORMATS as readonly string[]).includes(row.format) ? [] : [{ value: row.format, label: row.format }]),
            ...SPYSERVER_FORMATS.map((format) => ({ value: format, label: t(`configuration.remote.formats.${format}` as TranslationKey) })),
          ],
        },
        value: row.format,
        shownWhen: { option: REMOTE_PROTOCOL, values: ['spyserver'] },
      }),
      field('remoteBiasTeeFork', `${REMOTE}biasTeeFork`, {
        label: t('configuration.remote.biasTeeFork'),
        help: t('configuration.remote.biasTeeForkHelp'),
        control: { type: 'switch' },
        value: row.biasTeeFork,
        shownWhen: { option: REMOTE_PROTOCOL, values: ['rtltcp'] },
      }),
      seconds('remoteConnectTimeout', 'connectTimeoutS', 'configuration.remote.connectTimeout', 'configuration.remote.connectTimeoutHelp'),
      seconds('remoteInactivityTimeout', 'inactivityTimeoutS', 'configuration.remote.inactivityTimeout', 'configuration.remote.inactivityTimeoutHelp'),
      field('remoteReconnect', REMOTE_RECONNECT, {
        label: t('configuration.remote.reconnect'),
        help: t('configuration.remote.reconnectHelp'),
        control: { type: 'switch' },
        value: row.reconnectEnabled,
      }),
      seconds('remoteInitialInterval', 'initialIntervalS', 'configuration.remote.initialInterval', 'configuration.remote.intervalHelp', {
        option: REMOTE_RECONNECT,
        values: [true],
      }),
      seconds('remoteMaxInterval', 'maxIntervalS', 'configuration.remote.maxInterval', 'configuration.remote.maxIntervalHelp', {
        option: REMOTE_RECONNECT,
        values: [true],
      }),
    );
  }
  const interval = (value: SettingValue) =>
    Number.isInteger(value) && Number(value) >= MIN_INTERVAL_MS && Number(value) <= MAX_INTERVAL_MS
      ? undefined
      : t('sdr.form.wholeNumber', { minimum: MIN_INTERVAL_MS, maximum: MAX_INTERVAL_MS });
  connection.push(
    field('connectAtStartup', `${DEVICE}connectAtStartup`, {
      label: t('sdr.form.connectAtStartup'),
      help: t('sdr.form.connectAtStartupHelp'),
      control: { type: 'switch' },
      value: entry.connectAtStartup,
    }),
    field('recordAtStartup', `${DEVICE}recordAtStartup`, {
      label: t('sdr.form.recordAtStartup'),
      help: t('sdr.form.recordAtStartupHelp'),
      control: { type: 'switch' },
      value: entry.recordAtStartup,
    }),
    field('reconnectEnabled', DEVICE_RECONNECT, {
      label: t('sdr.form.reconnectEnabled'),
      help: t('sdr.form.reconnectEnabledHelp'),
      control: { type: 'switch' },
      value: entry.reconnect.enabled,
    }),
    ...(
      [
        ['reconnectInitial', 'initialIntervalMs', 'sdr.form.reconnectInitial'],
        ['reconnectMax', 'maxIntervalMs', 'sdr.form.reconnectMax'],
      ] as const
    ).map(([id, key, label]) =>
      field(id, `${DEVICE}reconnect.${key}`, {
        label: t(label),
        help: t('sdr.form.milliseconds', { minimum: MIN_INTERVAL_MS, maximum: MAX_INTERVAL_MS }),
        control: { type: 'number', unit: 'ms', min: MIN_INTERVAL_MS, max: MAX_INTERVAL_MS, step: 1 },
        value: numberOr(entry.reconnect[key]),
        check: interval,
        shownWhen: { option: DEVICE_RECONNECT, values: [true] },
      }),
    ),
  );

  // Reception: the receiver settings, which follow what the receiver supports, then the Bias-T.
  const reception: SettingField[] = [];
  const calibration: SettingField[] = [];
  if (caps !== null && receiver !== null) {
    const suggested = input.needs === null ? null : suggestedRate(caps.sampleRates, input.needs.minSampleRate);
    const rateAdvice =
      input.needs === null
        ? t('sdr.advice.reading')
        : input.needs.receptions.length === 0
          ? t('sdr.advice.noReception')
          : input.needs.minSampleRate === null
            ? t('sdr.advice.noRequirement', { receptions: input.needs.receptions.join(', ') })
            : [
                t('sdr.advice.need', { receptions: input.needs.receptions.join(', '), value: megaRate(input.needs.minSampleRate) }),
                suggested === null
                  ? t('sdr.advice.noRateMeets', { value: megaRate(input.needs.minSampleRate) })
                  : t('sdr.advice.suggested', { value: megaRate(suggested) }),
              ].join(' ');
    const showRate = (value: number) => (value === suggested ? t('sdr.advice.suggestedOption', { value: rate(value) }) : rate(value));
    reception.push(
      field('remember', REMEMBER, {
        label: t('sdr.form.receiverRemember'),
        help: t('sdr.form.receiverRememberHelp'),
        control: { type: 'switch' },
        value: entry.settings !== null,
      }),
      field('frequency', `${DEVICE}settings.frequencyHz`, {
        label: t('sdr.form.frequency'),
        help: `${t('sdr.advice.frequency')} ${t('sdr.form.accepted', { values: describeSet(caps.frequencies, hz) })}`,
        control: { type: 'number', unit: t('sdr.form.frequencyUnit') },
        // Shown and typed in megahertz, stored in hertz.
        value: receiver.frequencyHz === null ? '' : receiver.frequencyHz / 1e6,
        check: (value) => (typeof value === 'number' && setAccepts(caps.frequencies, Math.round(value * 1e6)) ? undefined : required),
        shownWhen: whenRemembered,
      }),
      field('sampleRate', `${DEVICE}settings.sampleRate`, {
        label: t('sdr.form.sampleRate'),
        help: `${t('sdr.advice.sampleRate')} ${t('sdr.form.accepted', { values: describeSet(caps.sampleRates, rate) })} ${rateAdvice}`,
        control: setControl(caps.sampleRates, showRate, receiver.sampleRate === null ? { value: '', label: t('sdr.form.choose') } : null, 'S/s'),
        value: numberOr(receiver.sampleRate),
        check: (value) => (value !== '' && setAccepts(caps.sampleRates, Number(value)) ? undefined : required),
        shownWhen: whenRemembered,
      }),
    );
    const bandwidthHelp = [
      t('sdr.advice.bandwidth'),
      input.needs?.minBandwidthHz == null ? null : t('sdr.advice.bandwidthNeed', { value: megaHz(input.needs.minBandwidthHz) }),
      caps.bandwidths === null ? t('sdr.form.bandwidthUnsupported') : t('sdr.form.accepted', { values: describeSet(caps.bandwidths, hz) }),
    ]
      .filter((part) => part !== null)
      .join(' ');
    if (caps.bandwidths === null) {
      reception.push(
        field('bandwidth', `${DEVICE}settings.bandwidthHz`, {
          label: t('sdr.form.bandwidth'),
          help: bandwidthHelp,
          control: fact(t('states.unsupported')),
          value: '',
          shownWhen: whenRemembered,
        }),
      );
    } else if (caps.bandwidths.kind === 'list') {
      const bandwidths = caps.bandwidths;
      reception.push(
        field('bandwidth', `${DEVICE}settings.bandwidthHz`, {
          label: t('sdr.form.bandwidth'),
          help: bandwidthHelp,
          control: setControl(bandwidths, hz, { value: '', label: t('sdr.form.driverChoice') }),
          value: numberOr(receiver.bandwidthHz),
          check: (value) => (value === '' || setAccepts(bandwidths, Number(value)) ? undefined : required),
          shownWhen: whenRemembered,
        }),
      );
    } else {
      const bandwidths = caps.bandwidths;
      reception.push(
        field('bandwidth', BANDWIDTH_MODE, {
          label: t('sdr.form.bandwidth'),
          help: bandwidthHelp,
          control: {
            type: 'choice',
            choices: [
              { value: 'driver', label: t('sdr.form.driverChoice') },
              { value: 'set', label: t('receivers.bandwidthSet') },
            ],
          },
          value: receiver.bandwidthHz === null ? 'driver' : 'set',
          shownWhen: whenRemembered,
        }),
        field('bandwidth', `${DEVICE}settings.bandwidthHz`, {
          label: t('receivers.bandwidthValue'),
          control: setControl(bandwidths, hz, null, 'Hz'),
          value: numberOr(receiver.bandwidthHz, setMinimum(bandwidths) ?? ''),
          check: (value) => (setAccepts(bandwidths, Number(value)) ? undefined : required),
          shownWhen: { option: BANDWIDTH_MODE, values: ['set'] },
        }),
      );
    }
    const onlyFormat = caps.formats.length === 1 ? caps.formats[0] : undefined;
    const formatLabel = (format: { readonly format: string; readonly resolutionBits: number | null }) =>
      format.resolutionBits === null ? format.format : t('sdr.form.formatBits', { format: format.format, bits: format.resolutionBits });
    reception.push(
      field('format', `${DEVICE}settings.format`, {
        label: t('sdr.form.format'),
        help:
          onlyFormat !== undefined
            ? row !== null
              ? t('configuration.receivers.formatFromConnection')
              : t('sdr.form.formatFixed')
            : `${t('sdr.advice.format')} ${t('sdr.form.formatHelp')}`,
        control:
          onlyFormat !== undefined
            ? fact(formatLabel(onlyFormat))
            : {
                type: 'choice',
                choices: [
                  ...(receiver.format === '' ? [{ value: '', label: t('sdr.form.choose') }] : []),
                  ...caps.formats.map((format) => ({ value: format.format, label: formatLabel(format) })),
                ],
              },
        value: onlyFormat !== undefined ? '' : receiver.format,
        check: (value) => (value === '' ? required : undefined),
        shownWhen: whenRemembered,
      }),
    );

    const modes = gainModes(caps.gain);
    const many = modes.length > 1;
    const whenMode = (mode: GainMode) =>
      many ? ({ option: GAIN_MODE, values: [mode] } as const) : whenRemembered;
    const current: GainMode = modes.includes(receiver.gain.mode) ? receiver.gain.mode : (modes[0] ?? 'overall');
    if (modes.length === 0) {
      reception.push(
        field('gainMode', `${DEVICE}settings.gain`, {
          label: t('sdr.form.gain'),
          help: t('sdr.form.gainUnsupported'),
          control: fact(t('states.unsupported')),
          value: '',
          shownWhen: whenRemembered,
        }),
      );
    }
    if (many) {
      reception.push(
        field('gainMode', GAIN_MODE, {
          label: t('sdr.form.gainMode'),
          help: `${t('sdr.advice.gain')} ${t('sdr.form.gainModeHelp')}`,
          control: { type: 'choice', choices: modes.map((mode) => ({ value: mode, label: t(`sdr.form.gainModes.${mode}` as TranslationKey) })) },
          value: current,
          shownWhen: whenRemembered,
        }),
      );
    }
    const overallSet = caps.gain.overall;
    if (overallSet !== null) {
      const gain = gainOf(receiver, caps, 'overall');
      reception.push(
        field('gainOverall', `${DEVICE}settings.gain.db`, {
          label: t('sdr.form.gainOverall'),
          help: `${many ? '' : `${t('sdr.advice.gain')} `}${t('sdr.form.accepted', { values: describeSet(overallSet, db) })}`,
          control: setControl(overallSet, db, null, 'dB'),
          value: numberOr(gain.mode === 'overall' ? gain.db : null),
          check: (value) => (value !== '' && setAccepts(overallSet, Number(value)) ? undefined : required),
          shownWhen: whenMode('overall'),
        }),
      );
    }
    const stagesGain = caps.gain.stages.length > 0 ? gainOf(receiver, caps, 'stages') : null;
    caps.gain.stages.forEach((stage) => {
      const decibels = stage.scale.kind === 'decibels';
      const set: SdrValueSet =
        stage.scale.kind === 'decibels' ? stage.scale.values : { kind: 'ranges', ranges: [{ min: 0, max: stage.scale.max, step: 1 }] };
      const draft = stagesGain?.mode === 'stages' ? stagesGain.stages.find((entry) => entry.stage === stage.name) : undefined;
      reception.push(
        field('gainStage', `${STAGE}${stage.name}`, {
          label: t('sdr.form.gainStage', { stage: stage.name }),
          help: decibels
            ? t('sdr.form.accepted', { values: describeSet(set, db) })
            : t('sdr.form.indexRange', { maximum: formatNumber(stage.scale.kind === 'index' ? stage.scale.max : 0) }),
          control: setControl(set, decibels ? db : (value) => formatNumber(value), null, decibels ? 'dB' : undefined),
          value: numberOr(draft?.value ?? null),
          check: (value) => (value !== '' && setAccepts(set, Number(value)) ? undefined : required),
          shownWhen: whenMode('stages'),
        }),
      );
    });
    if (caps.gain.presets.length > 0) {
      const gain = gainOf(receiver, caps, 'preset');
      const name = gain.mode === 'preset' ? gain.name : (caps.gain.presets[0]?.name ?? '');
      const maximum = Math.max(...caps.gain.presets.map((preset) => preset.maxIndex));
      reception.push(
        field('gainPreset', `${DEVICE}settings.gain.name`, {
          label: t('sdr.form.gainPreset'),
          control: { type: 'choice', choices: caps.gain.presets.map((preset) => ({ value: preset.name, label: preset.name })) },
          value: name,
          shownWhen: whenMode('preset'),
        }),
        field('gainPresetIndex', `${DEVICE}settings.gain.index`, {
          label: t('sdr.form.gainPresetIndex'),
          help: t('sdr.form.indexRange', { maximum: formatNumber(caps.gain.presets.find((preset) => preset.name === name)?.maxIndex ?? maximum) }),
          control: { type: 'number', min: 0, max: maximum, step: 1 },
          value: numberOr(gain.mode === 'preset' ? gain.index : 0),
          check: (value) => (Number.isInteger(value) && Number(value) >= 0 && Number(value) <= maximum ? undefined : required),
          shownWhen: whenMode('preset'),
        }),
      );
    }

    const [onlyAgc] = caps.agcModes;
    reception.push(
      onlyAgc === undefined
        ? field('agc', `${DEVICE}settings.agc`, {
            label: t('sdr.form.agc'),
            help: t('sdr.form.agcUnsupported'),
            control: fact(t('states.unsupported')),
            value: '',
            shownWhen: whenRemembered,
          })
        : caps.agcModes.length === 1
          ? field('agc', `${DEVICE}settings.agc`, {
              label: t('sdr.form.agc'),
              help: t('sdr.form.agcHelp', { mode: onlyAgc }),
              control: { type: 'switch' },
              value: receiver.agc === onlyAgc,
              shownWhen: whenRemembered,
            })
          : field('agc', `${DEVICE}settings.agc`, {
              label: t('sdr.form.agc'),
              help: t('sdr.form.agcModesHelp'),
              control: {
                type: 'choice',
                choices: [{ value: '', label: t('sdr.form.agcOff') }, ...caps.agcModes.map((mode) => ({ value: mode, label: mode }))],
              },
              value: receiver.agc ?? '',
              shownWhen: whenRemembered,
            }),
    );

    for (const descriptor of caps.deviceSettings) {
      const value = settingValue(descriptor, receiver.deviceSettings[descriptor.key]);
      const option = `${DEVICE_SETTING}${descriptor.key}`;
      if (descriptor.kind === 'bool') {
        calibration.push(
          field('deviceSetting', option, { label: descriptor.label, control: { type: 'switch' }, value: value === true, shownWhen: whenRemembered }),
        );
      } else if (descriptor.kind === 'choice') {
        calibration.push(
          field('deviceSetting', option, {
            label: descriptor.label,
            control: { type: 'choice', choices: descriptor.choices.map((choice) => ({ value: choice, label: choice })) },
            value: value === null ? '' : String(value),
            shownWhen: whenRemembered,
          }),
        );
      } else {
        const { min, max, step } = descriptor;
        const integer = descriptor.kind === 'integer';
        calibration.push(
          field('deviceSetting', option, {
            label: descriptor.label,
            help: min !== null && max !== null ? t('sdr.form.accepted', { values: `${formatNumber(min)}–${formatNumber(max)}` }) : undefined,
            control: { type: 'number', min: min ?? undefined, max: max ?? undefined, step: step ?? undefined },
            value: typeof value === 'number' ? value : '',
            check: (entry) =>
              typeof entry === 'number' &&
              (!integer || Number.isInteger(entry)) &&
              (min === null || entry >= min) &&
              (max === null || entry <= max) &&
              (step === null || step <= 1 || min === null || (entry - min) % step === 0)
                ? undefined
                : required,
            shownWhen: whenRemembered,
          }),
        );
      }
    }
  }

  // The Bias-T is switched on only by a decision: the save asks first (`biasTurnsOn`).
  const biasSupported = caps?.biasTee.supported === true;
  if (biasSupported || entry.biasTee) {
    reception.push(
      field('biasTee', `${DEVICE}biasTee`, {
        label: t('sdr.form.biasSwitch'),
        help: biasSupported
          ? `${t('sdr.advice.biasTee')} ${t('sdr.form.biasHelp')}`
          : caps === null
            ? t('sdr.form.biasStoredOn')
            : t('sdr.form.biasStoredOnUnsupported'),
        control: { type: 'switch' },
        value: entry.biasTee,
      }),
    );
  }

  return [
    { id: 'connection', label: t('receivers.group.connection'), fields: connection },
    { id: 'reception', label: t('receivers.group.reception'), fields: reception },
    { id: 'calibration', label: t('receivers.group.calibration'), fields: calibration },
  ].filter((group) => group.fields.length > 0);
}

/** Whether the changes switch the Bias-T on: the save asks first, as the dialog did. */
export function biasTurnsOn(changes: Readonly<Record<string, unknown>>): boolean {
  return changes[`${DEVICE}biasTee`] === true;
}

function asNumber(value: unknown): number | null {
  return typeof value === 'number' && Number.isFinite(value) ? value : null;
}

/** The receiver settings with the changed fields of the section applied. */
function applyReceiver(receiver: ReceiverDraft, caps: SdrCapabilities, changes: Readonly<Record<string, unknown>>): ReceiverDraft {
  const has = (option: string) => Object.hasOwn(changes, option);
  const get = (option: string) => changes[option];
  let next: ReceiverDraft = { ...receiver };
  if (has(`${DEVICE}settings.frequencyHz`)) {
    const mhz = asNumber(get(`${DEVICE}settings.frequencyHz`));
    next = { ...next, frequencyHz: mhz === null ? null : Math.round(mhz * 1e6) };
  }
  if (has(`${DEVICE}settings.sampleRate`)) {
    const value = get(`${DEVICE}settings.sampleRate`);
    next = { ...next, sampleRate: value === '' ? null : asNumber(Number(value)) };
  }
  if (get(BANDWIDTH_MODE) === 'driver') {
    next = { ...next, bandwidthHz: null };
  } else if (has(`${DEVICE}settings.bandwidthHz`) || get(BANDWIDTH_MODE) === 'set') {
    const value = has(`${DEVICE}settings.bandwidthHz`) ? get(`${DEVICE}settings.bandwidthHz`) : (next.bandwidthHz ?? (caps.bandwidths === null ? null : setMinimum(caps.bandwidths)));
    next = { ...next, bandwidthHz: value === '' || value === null ? null : asNumber(Number(value)) };
  }
  if (has(`${DEVICE}settings.format`)) next = { ...next, format: String(get(`${DEVICE}settings.format`)) };

  const modes = gainModes(caps.gain);
  const mode: GainMode = has(GAIN_MODE)
    ? (get(GAIN_MODE) as GainMode)
    : modes.includes(next.gain.mode)
      ? next.gain.mode
      : (modes[0] ?? 'overall');
  if (modes.length > 0) {
    let gain = gainOf(next, caps, mode);
    if (gain.mode === 'overall' && has(`${DEVICE}settings.gain.db`)) gain = { mode: 'overall', db: asNumber(get(`${DEVICE}settings.gain.db`)) };
    if (gain.mode === 'stages') {
      const stages = gain.stages;
      gain = {
        mode: 'stages',
        stages: caps.gain.stages.map((stage) => {
          const option = `${STAGE}${stage.name}`;
          const known = stages.find((entry) => entry.stage === stage.name);
          const unit = stage.scale.kind === 'decibels' ? 'db' : 'index';
          return has(option) ? { stage: stage.name, unit, value: asNumber(get(option)) } : (known ?? { stage: stage.name, unit, value: null });
        }),
      };
    }
    if (gain.mode === 'preset') {
      const name = has(`${DEVICE}settings.gain.name`) ? String(get(`${DEVICE}settings.gain.name`)) : gain.name;
      const index = has(`${DEVICE}settings.gain.index`) ? asNumber(get(`${DEVICE}settings.gain.index`)) : name === gain.name ? gain.index : 0;
      gain = { mode: 'preset', name, index };
    }
    next = { ...next, gain };
  }

  if (has(`${DEVICE}settings.agc`)) {
    const value = get(`${DEVICE}settings.agc`);
    const [only] = caps.agcModes;
    next = {
      ...next,
      agc: typeof value === 'boolean' ? (value && only !== undefined ? only : null) : value === '' ? null : String(value),
    };
  }
  const deviceSettings = { ...next.deviceSettings };
  for (const descriptor of caps.deviceSettings) {
    const option = `${DEVICE_SETTING}${descriptor.key}`;
    if (!has(option)) continue;
    const value = get(option);
    deviceSettings[descriptor.key] = typeof value === 'boolean' || typeof value === 'number' || typeof value === 'string' ? value : null;
  }
  return { ...next, deviceSettings };
}

/** What the changed fields of the section come to: the options to save, or why they cannot be. */
export type ReceiverChanges =
  | { readonly ok: true; readonly changes: Readonly<Record<string, unknown>> }
  | { readonly ok: false; readonly reason: RemoteRowReason | 'incompleteDevice' };

/**
 * The changes of `sdr.devices` and `sdr.remoteSources` the changed fields stand for, as the dialog
 * saved them: the entry of this receiver alone, the list of sources with this one row changed, and a
 * protocol change drops the receiver settings of the old protocol.
 */
export function applyReceiverChanges(
  input: ReceiverSettingsInput,
  options: { readonly devices: string | null; readonly remotes: string | null },
  changes: Readonly<Record<string, unknown>>,
): ReceiverChanges {
  const { entry, row } = modelOf(input);
  const caps = input.capabilities;
  const result: Record<string, unknown> = {};
  const keys = Object.keys(changes);
  const hadEntry = Object.hasOwn(input.entries, input.deviceId);

  let protocolChanged = false;
  if (row !== null && keys.some((key) => key.startsWith(REMOTE))) {
    const get = (key: keyof RemoteSourceRow) => changes[`${REMOTE}${key}`];
    const text = (key: RowText) => (Object.hasOwn(changes, `${REMOTE}${key}`) ? String(get(key)) : row[key]);
    const protocol = text('protocol');
    protocolChanged = protocol !== row.protocol;
    // A port still at the default of the other protocol follows the protocol; one the operator typed stays.
    const portTyped = Object.hasOwn(changes, `${REMOTE}port`);
    const portIsDefault = Object.values(DEFAULT_PORTS).map(String).includes(row.port.trim()) || row.port === '';
    const port =
      protocolChanged && !portTyped && portIsDefault && protocol in DEFAULT_PORTS
        ? String(DEFAULT_PORTS[protocol as keyof typeof DEFAULT_PORTS])
        : text('port');
    const next: RemoteSourceRow = {
      ...row,
      name: text('name'),
      protocol,
      host: text('host'),
      port,
      format: text('format'),
      biasTeeFork: Object.hasOwn(changes, `${REMOTE}biasTeeFork`) ? get('biasTeeFork') === true : row.biasTeeFork,
      reconnectEnabled: Object.hasOwn(changes, `${REMOTE}reconnectEnabled`) ? get('reconnectEnabled') === true : row.reconnectEnabled,
      connectTimeoutS: text('connectTimeoutS'),
      inactivityTimeoutS: text('inactivityTimeoutS'),
      initialIntervalS: text('initialIntervalS'),
      maxIntervalS: text('maxIntervalS'),
    };
    const rows = input.remotes.map((current, at) => (at === input.remoteIndex ? next : current));
    const reason = rowProblem(next, rows, input.remoteIndex);
    if (reason !== null) return { ok: false, reason };
    if (options.remotes !== null) result[options.remotes] = rowsToJson(rows);
  }

  if (options.devices !== null) {
    if (protocolChanged) {
      // The receiver settings belong to the driver of the saved source.
      if (hadEntry) result[options.devices] = Object.fromEntries(Object.entries(input.entries).filter(([key]) => key !== input.deviceId));
    } else if (keys.some((key) => key.startsWith(DEVICE))) {
      const get = (option: string) => changes[`${DEVICE}${option}`];
      const has = (option: string) => Object.hasOwn(changes, `${DEVICE}${option}`);
      let next: EntryDraft = {
        ...entry,
        connectAtStartup: has('connectAtStartup') ? get('connectAtStartup') === true : entry.connectAtStartup,
        recordAtStartup: has('recordAtStartup') ? get('recordAtStartup') === true : entry.recordAtStartup,
        biasTee: has('biasTee') ? get('biasTee') === true : entry.biasTee,
        reconnect: {
          enabled: has('reconnect.enabled') ? get('reconnect.enabled') === true : entry.reconnect.enabled,
          initialIntervalMs: has('reconnect.initialIntervalMs') ? asNumber(get('reconnect.initialIntervalMs')) : entry.reconnect.initialIntervalMs,
          maxIntervalMs: has('reconnect.maxIntervalMs') ? asNumber(get('reconnect.maxIntervalMs')) : entry.reconnect.maxIntervalMs,
        },
      };
      const remember = has('settings') ? get('settings') === true : entry.settings !== null;
      if (!remember) {
        next = { ...next, settings: null };
      } else if (caps !== null) {
        next = { ...next, settings: applyReceiver(receiverOf(entry, caps) ?? defaultReceiver(caps), caps, changes) };
      }
      if (!entryIsComplete(next)) return { ok: false, reason: 'incompleteDevice' };
      result[options.devices] = { ...input.entries, [input.deviceId]: entryToJson(next) };
    }
  }
  return { ok: true, changes: result };
}

/** Where a problem of the server inside a remote row goes: its path in the row, by the field of the section. */
const REMOTE_PATHS: Readonly<Record<string, string>> = {
  id: 'id',
  name: 'name',
  protocol: 'protocol',
  host: 'host',
  port: 'port',
  'options.spyserver.format': 'format',
  'options.rtltcp.biasTeeFork': 'biasTeeFork',
  connectTimeoutMs: 'connectTimeoutS',
  inactivityTimeoutMs: 'inactivityTimeoutS',
  'reconnect.enabled': 'reconnectEnabled',
  'reconnect.initialIntervalMs': 'initialIntervalS',
  'reconnect.maxIntervalMs': 'maxIntervalS',
};

/** The option of a problem path inside the device entry: the field that edits it, or the nearest one above it. */
function deviceOption(path: string, input: ReceiverSettingsInput, options: ReadonlySet<string>): string | null {
  const stage = /^settings\.gain\.stages\[(\d+)\]/.exec(path);
  if (stage !== null) {
    const name = input.capabilities?.gain.stages[Number(stage[1])]?.name;
    if (name !== undefined && options.has(`${STAGE}${name}`)) return `${STAGE}${name}`;
  }
  if (path === 'settings.gain' && options.has(GAIN_MODE)) return GAIN_MODE;
  if (path === 'settings.bandwidthHz' && options.has(BANDWIDTH_MODE) && !options.has(`${DEVICE}settings.bandwidthHz`)) return BANDWIDTH_MODE;
  let candidate = path;
  for (;;) {
    if (options.has(`${DEVICE}${candidate}`)) return `${DEVICE}${candidate}`;
    const dot = candidate.lastIndexOf('.');
    if (dot < 0) return null;
    candidate = candidate.slice(0, dot);
  }
}

/**
 * The problems of the server (by option of the section and path inside it) on the fields of the
 * receiver's Settings section; the ones that belong to no field are returned as text.
 */
export function placeProblems(
  details: Readonly<Record<string, Readonly<Record<string, string>>>>,
  input: ReceiverSettingsInput,
  options: { readonly devices: string | null; readonly remotes: string | null },
  fieldOptions: readonly string[],
): { readonly details: Record<string, Record<string, string>>; readonly rest: readonly string[] } {
  const known = new Set(fieldOptions);
  const placed: Record<string, Record<string, string>> = {};
  const rest: string[] = [];
  const put = (option: string | null, message: string) => {
    if (option === null || !known.has(option)) {
      rest.push(message);
      return;
    }
    (placed[option] ??= {})[''] ??= message;
  };
  const devices = options.devices === null ? undefined : details[`sdr.${options.devices}`];
  for (const [path, message] of Object.entries(devices ?? {})) {
    const prefix = `${input.deviceId}.`;
    if (path === input.deviceId) rest.push(message);
    else if (path.startsWith(prefix)) put(deviceOption(path.slice(prefix.length), input, known), message);
  }
  const remotes = options.remotes === null ? undefined : details[`sdr.${options.remotes}`];
  for (const [path, message] of Object.entries(remotes ?? {})) {
    const prefix = `${String(input.remoteIndex)}.`;
    if (input.remoteIndex < 0 || !path.startsWith(prefix)) continue;
    const inner = path.slice(prefix.length);
    const key = REMOTE_PATHS[inner] ?? Object.entries(REMOTE_PATHS).find(([from]) => inner.startsWith(`${from}.`))?.[1];
    put(key === undefined ? null : `${REMOTE}${key}`, message);
  }
  for (const [option, inner] of Object.entries(details)) {
    if (option === `sdr.${options.devices ?? ''}` || option === `sdr.${options.remotes ?? ''}`) continue;
    rest.push(...Object.values(inner));
  }
  return { details: placed, rest };
}

/** Whether an entry of `sdr.devices` (as stored) holds receiver settings. */
export function hasReceiverSettings(value: unknown): boolean {
  return isRecord(value) && isRecord(value['settings']);
}
