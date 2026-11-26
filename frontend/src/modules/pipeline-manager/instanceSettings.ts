// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  PipelineParameter,
  PipelineParameterChange,
  PipelineStage,
  PluginMetadata,
  PluginSummary,
  SatelliteList,
  SdrDevice,
  StandardStateName,
} from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import type { I18n } from '../../i18n/context';
import type { SettingField, SettingsGroup, SettingValue } from '../../shared/collection';
import { PIPELINE_PRODUCT_PARAMETERS, PIPELINE_SETTING_MODES, type PipelineSettingId } from '../../shared/interfaceMode';
import {
  DEFAULT_PASS_MARGIN_SECONDS,
  MAX_PASS_MARGIN_SECONDS,
  effectiveValue,
  pipelineOf,
  stagesOf,
  withParameterDraft,
  withPipeline,
  withPlugin,
  type InstanceRow,
  type InstanceSource,
} from '../configuration/pipelineInstances';
import { addressOf, protocolName } from '../sdr/remote';
import { isActive } from './parameters';

/**
 * The Settings section of one pipeline instance in the Pipeline Manager (task 330, ADR-038 decisions
 * 5, 6, 8): the entry of `pipelines.instances` in the groups *Reception*, *Products* and one group per
 * stage, and the way the edited fields go back into that entry. No component state and no JSX; nothing
 * about a plugin is written here: pipelines, stages and parameters come from the station.
 */

export type SettingTexts = Pick<I18n, 't' | 'has' | 'formatNumber'>;

/** How an instance starts: by hand, with the station (`autostart`) or with the passes (`passGate`). */
export type StartChoice = 'manual' | 'station' | 'passes';

/** The option name of the parameter `key` of stage `stage` in the changes of the Settings block. */
export const PARAMETER_PREFIX = 'parameters.';
export const parameterOption = (stage: string, key: string) => `${PARAMETER_PREFIX}${stage}.${key}`;

export interface InstanceSettingsInput {
  /** The stored row of the instance, from `pipelines.instances`. */
  readonly row: InstanceRow;
  /** The registered plugins. */
  readonly plugins: readonly PluginSummary[];
  /** The metadata of the row's plugin, when it is known. */
  readonly metadata: PluginMetadata | null;
  /** The receivers an instance can read from (configured or remote). */
  readonly devices: readonly SdrDevice[];
  /** The raw IQ files the configuration declares. */
  readonly playbackNames: readonly string[];
  readonly satellites: SatelliteList | null;
  /** The stages as the running instance reports them, when its detail is read. */
  readonly detailStages: readonly PipelineStage[] | null;
  /**
   * The row is not read from the configuration (an account without `config.view`): the parameters
   * show the values the running instance reports.
   */
  readonly valuesInEffect?: boolean | undefined;
}

function mode(id: PipelineSettingId) {
  return PIPELINE_SETTING_MODES[id];
}

export function startOf(row: InstanceRow): StartChoice {
  if (row.passGate !== null) return 'passes';
  return row.autostart ? 'station' : 'manual';
}

/** `device:<id>` or `file:<name>`: the value of the receiver choice. */
export const encodeSource = (source: InstanceSource | null) => (source === null ? '' : `${source.kind}:${source.id}`);

export function decodeSource(value: string): InstanceSource | null {
  const at = value.indexOf(':');
  if (at < 0) return null;
  const kind = value.slice(0, at);
  return kind === 'device' || kind === 'file' ? { kind, id: value.slice(at + 1) } : null;
}

/**
 * The stages whose parameters the Settings show: those the plugin declares, with the stored value of
 * this instance (its value or the default); without the plugin's metadata, those the running
 * instance reports. A stage whose parameters the application does not know (`null`) has none here.
 */
export function settingStages(input: InstanceSettingsInput): readonly PipelineStage[] {
  if (input.valuesInEffect === true) return input.detailStages ?? [];
  const pipeline = input.metadata === null ? null : pipelineOf(input.metadata.availablePipelines, input.row.pipeline);
  if (pipeline !== null) return stagesOf(input.row, pipeline);
  return (input.detailStages ?? []).map((stage) => ({
    ...stage,
    parameters: stage.parameters.map((parameter) => ({ ...parameter, value: effectiveValue(input.row, stage.id, parameter) })),
  }));
}

/** Stages the plugin declares with parameters the application does not know. */
export function unknownStages(input: InstanceSettingsInput): readonly string[] {
  const pipeline = input.metadata === null ? null : pipelineOf(input.metadata.availablePipelines, input.row.pipeline);
  return pipeline === null ? [] : pipeline.stages.filter((stage) => stage.parameters === null).map((stage) => stage.id);
}

/** The text that describes a parameter: its translation, or its key. */
export function parameterLabel(parameter: PipelineParameter, texts: SettingTexts): string {
  return texts.has(parameter.descriptionKey) ? texts.t(parameter.descriptionKey as TranslationKey) : parameter.key;
}

function parameterField(stage: string, parameter: PipelineParameter, texts: SettingTexts): SettingField {
  const { t, formatNumber } = texts;
  const { kind } = parameter;
  const fallback = typeof parameter.default === 'boolean' ? (parameter.default ? t('pipelines.settings.on') : t('pipelines.settings.off')) : typeof parameter.default === 'number' ? formatNumber(parameter.default) : parameter.default;
  const help = [
    t('pipelines.settings.defaultValue', { value: fallback === '' ? '—' : fallback }),
    parameter.live ? null : t('pipelines.settings.notLive'),
  ]
    .filter((part) => part !== null)
    .join(' ');
  const base = {
    key: `${stage}.${parameter.key}`,
    option: parameterOption(stage, parameter.key),
    label: parameterLabel(parameter, texts),
    help,
    value: parameter.value,
    mode: PIPELINE_PRODUCT_PARAMETERS[parameter.key] ?? ('advanced' as const),
  };
  switch (kind.type) {
    case 'boolean':
      return { ...base, control: { type: 'switch' } };
    case 'enumeration':
      return { ...base, control: { type: 'choice', choices: kind.choices.map((choice) => ({ value: choice, label: choice })) } };
    case 'text':
      return { ...base, control: { type: 'text', maxLength: kind.maxLen } };
    case 'integer':
    case 'float':
      return {
        ...base,
        control: { type: 'number', unit: parameter.unit ?? undefined, min: kind.min, max: kind.max, step: kind.type === 'integer' ? kind.step : undefined },
        check: (value) => {
          if (typeof value !== 'number') return t('pipelines.notNumber');
          if (kind.type === 'integer' && !Number.isInteger(value)) return t('pipelines.notWhole');
          if (value < kind.min || value > kind.max) return t('pipelines.range', { min: formatNumber(kind.min), max: formatNumber(kind.max) });
          return undefined;
        },
      };
  }
}

const marginCheck =
  (texts: SettingTexts) =>
  (value: SettingValue): string | undefined =>
    typeof value === 'number' && Number.isInteger(value) && value >= 0 && value <= MAX_PASS_MARGIN_SECONDS
      ? undefined
      : texts.t('pipelines.range', { min: texts.formatNumber(0), max: texts.formatNumber(MAX_PASS_MARGIN_SECONDS) });

function deviceLabel(device: SdrDevice, texts: SettingTexts): string {
  const { t } = texts;
  if (device.remote != null) {
    return t('pipelines.settings.remoteReceiver', {
      name: device.remote.name,
      protocol: protocolName(device.remote.protocol),
      address: addressOf(device.remote.host, device.remote.port),
    });
  }
  return t('pipelines.settings.localReceiver', { name: device.model ?? device.driver, id: device.id });
}

/** The groups of the Settings section: *Reception*, then *Products*, then one per stage with parameters. */
export function instanceSettingsGroups(input: InstanceSettingsInput, texts: SettingTexts): SettingsGroup[] {
  const { t } = texts;
  const { row, metadata } = input;
  const start = startOf(row);

  // Plugins that cannot run are not offered; the stored one stays, named, so the operator sees what the file says.
  const runnable = input.plugins.filter((plugin) => plugin.id !== null && plugin.state !== 'error' && plugin.state !== 'unsupported');
  const pluginChoices = runnable.map((plugin) => ({ value: plugin.id as string, label: plugin.name ?? (plugin.id as string) }));
  if (row.plugin !== '' && !pluginChoices.some((choice) => choice.value === row.plugin)) {
    pluginChoices.unshift({ value: row.plugin, label: t('configuration.instances.notInstalled', { name: row.plugin }) });
  }

  const pipelines = metadata?.availablePipelines ?? [];
  const pipelineChoices = pipelines.map((pipeline) => ({ value: pipeline.id, label: pipeline.name }));
  if (row.pipeline !== '' && !pipelineChoices.some((choice) => choice.value === row.pipeline)) {
    pipelineChoices.unshift({ value: row.pipeline, label: row.pipeline });
  }

  const sourceChoices = [
    ...input.devices.map((device) => ({ value: `device:${device.id}`, label: deviceLabel(device, texts) })),
    ...input.playbackNames.map((name) => ({ value: `file:${name}`, label: t('pipelines.settings.fileSource', { name }) })),
  ];
  const storedSource = encodeSource(row.source);
  if (storedSource !== '' && !sourceChoices.some((choice) => choice.value === storedSource)) {
    sourceChoices.unshift({ value: storedSource, label: t('configuration.instances.notDeclared', { name: row.source?.id ?? '' }) });
  }
  if (storedSource === '') sourceChoices.unshift({ value: '', label: t('configuration.instances.chooseSource') });

  const supported = new Set(metadata?.supportedSatellites ?? []);
  const profiles = (input.satellites?.profiles ?? []).filter((view) => supported.has(view.profile.id));
  const satelliteChoices = [
    { value: '', label: t('configuration.instances.noSatellite') },
    ...profiles.map((view) => ({ value: view.profile.id, label: view.profile.name })),
  ];
  if (row.satellite !== '' && !satelliteChoices.some((choice) => choice.value === row.satellite)) {
    satelliteChoices.push({ value: row.satellite, label: t('configuration.instances.notInstalled', { name: row.satellite }) });
  }

  const gate = row.passGate;
  const passes = { option: 'start', values: ['passes'] } as const;
  const reception: SettingField[] = [
    {
      key: 'plugin',
      option: 'plugin',
      label: t('configuration.instances.plugin'),
      help: t('pipelines.settings.pluginHelp'),
      control: { type: 'choice', choices: pluginChoices },
      value: row.plugin,
      mode: mode('plugin'),
    },
    {
      key: 'pipeline',
      option: 'pipeline',
      label: t('configuration.instances.pipeline'),
      help: t('configuration.instances.pipelineHelp'),
      control: { type: 'choice', choices: pipelineChoices },
      value: row.pipeline,
      mode: mode('pipeline'),
    },
    {
      key: 'source',
      option: 'source',
      label: t('pipelines.settings.receiver'),
      help: t('configuration.instances.sourceHelp'),
      control: { type: 'choice', choices: sourceChoices },
      value: storedSource,
      mode: mode('source'),
    },
    {
      key: 'satellite',
      option: 'satellite',
      label: t('configuration.instances.satellite'),
      help: metadata !== null && supported.size === 0 ? t('configuration.instances.noSupportedSatellite') : t('configuration.instances.satelliteHelp'),
      control: { type: 'choice', choices: satelliteChoices },
      value: row.satellite,
      mode: mode('satellite'),
    },
    {
      key: 'start',
      option: 'start',
      label: t('pipelines.settings.start'),
      help: t('pipelines.settings.startHelp'),
      control: {
        type: 'choice',
        choices: [
          { value: 'manual', label: t('pipelines.manualStart') },
          { value: 'station', label: t('pipelines.settings.startStation') },
          { value: 'passes', label: t('pipelines.settings.startPasses') },
        ],
      },
      value: start,
      mode: mode('start'),
    },
    {
      key: 'passGate.startMarginSeconds',
      option: 'passGateStart',
      label: t('configuration.instances.passGateStart'),
      help: t('configuration.instances.passGateMarginHelp', { maximum: texts.formatNumber(MAX_PASS_MARGIN_SECONDS) }),
      control: { type: 'number', unit: 's', min: 0, max: MAX_PASS_MARGIN_SECONDS, step: 1 },
      value: gate?.startMarginSeconds ?? DEFAULT_PASS_MARGIN_SECONDS,
      mode: mode('passGateStart'),
      check: marginCheck(texts),
      shownWhen: passes,
    },
    {
      key: 'passGate.stopMarginSeconds',
      option: 'passGateStop',
      label: t('configuration.instances.passGateStop'),
      help: t('configuration.instances.passGateMarginHelp', { maximum: texts.formatNumber(MAX_PASS_MARGIN_SECONDS) }),
      control: { type: 'number', unit: 's', min: 0, max: MAX_PASS_MARGIN_SECONDS, step: 1 },
      value: gate?.stopMarginSeconds ?? DEFAULT_PASS_MARGIN_SECONDS,
      mode: mode('passGateStop'),
      check: marginCheck(texts),
      shownWhen: passes,
    },
  ];

  const stages = settingStages(input);
  const isProduct = (parameter: PipelineParameter) => Object.hasOwn(PIPELINE_PRODUCT_PARAMETERS, parameter.key);
  const products: SettingField[] = [
    {
      key: 'passGate.recordIq',
      option: 'recordIq',
      label: t('configuration.instances.passGateRecordIq'),
      help: t('configuration.instances.passGateRecordIqHelp'),
      control: { type: 'switch' },
      value: gate?.recordIq ?? false,
      mode: mode('recordIq'),
      shownWhen: passes,
    },
    ...stages.flatMap((stage) => stage.parameters.filter(isProduct).map((parameter) => parameterField(stage.id, parameter, texts))),
  ];

  const groups: SettingsGroup[] = [
    { id: 'reception', label: t('pipelines.settings.reception'), fields: reception },
    { id: 'products', label: t('pipelines.settings.products'), fields: products },
  ];
  for (const stage of stages) {
    const fields = stage.parameters.filter((parameter) => !isProduct(parameter)).map((parameter) => parameterField(stage.id, parameter, texts));
    if (fields.length > 0) groups.push({ id: `stage:${stage.id}`, label: t('pipelines.parametersOf', { stage: stage.id }), fields });
  }
  return groups;
}

export type ApplyReason = 'recordIqNeedsReceiver' | 'badParameter';

/**
 * The row after the changes of the Settings block (by option name), for a row whose plugin did not
 * change. A new pipeline drops the parameters of the old one, and the parameter changes with it.
 */
export function applyInstanceChanges(
  row: InstanceRow,
  stages: readonly PipelineStage[],
  changes: Readonly<Record<string, SettingValue>>,
): { readonly ok: true; readonly row: InstanceRow } | { readonly ok: false; readonly reason: ApplyReason } {
  let next = row;
  const pipeline = changes['pipeline'];
  const newPipeline = typeof pipeline === 'string' && pipeline !== row.pipeline;
  if (newPipeline) next = withPipeline(next, pipeline);
  if (typeof changes['source'] === 'string') next = { ...next, source: decodeSource(changes['source']) };
  if (typeof changes['satellite'] === 'string') next = { ...next, satellite: changes['satellite'] };
  const start = typeof changes['start'] === 'string' ? (changes['start'] as StartChoice) : startOf(next);
  if (start === 'passes') {
    const gate = next.passGate ?? { startMarginSeconds: DEFAULT_PASS_MARGIN_SECONDS, stopMarginSeconds: DEFAULT_PASS_MARGIN_SECONDS, recordIq: false };
    const number = (option: string, fallback: number) => {
      const value = changes[option];
      return typeof value === 'number' ? value : fallback;
    };
    next = {
      ...next,
      autostart: false,
      passGate: {
        startMarginSeconds: number('passGateStart', gate.startMarginSeconds),
        stopMarginSeconds: number('passGateStop', gate.stopMarginSeconds),
        recordIq: typeof changes['recordIq'] === 'boolean' ? changes['recordIq'] : gate.recordIq,
      },
    };
    if (next.passGate?.recordIq === true && next.source?.kind !== 'device') return { ok: false, reason: 'recordIqNeedsReceiver' };
  } else {
    next = { ...next, autostart: start === 'station', passGate: null };
  }
  if (!newPipeline) {
    for (const [option, value] of Object.entries(changes)) {
      if (!option.startsWith(PARAMETER_PREFIX)) continue;
      const found = findParameter(stages, option);
      if (found === null) continue;
      next = withParameterDraft(next, found.stage, found.parameter, typeof value === 'boolean' ? value : String(value));
    }
    if (next.invalid.length > 0) return { ok: false, reason: 'badParameter' };
  }
  return { ok: true, row: next };
}

/** The row with another plugin: its pipeline the one chosen when the plugin has it, else its first; a satellite it does not support dropped. */
export function withNewPlugin(
  row: InstanceRow,
  metadata: PluginMetadata,
  changes: Readonly<Record<string, SettingValue>>,
): InstanceRow {
  const cleared = withPlugin(row, metadata.id);
  const wanted = typeof changes['pipeline'] === 'string' ? changes['pipeline'] : row.pipeline;
  const pipeline = pipelineOf(metadata.availablePipelines, wanted)?.id ?? metadata.availablePipelines[0]?.id ?? '';
  const satellite = typeof changes['satellite'] === 'string' ? changes['satellite'] : row.satellite;
  return { ...cleared, pipeline, satellite: metadata.supportedSatellites.includes(satellite) ? satellite : '' };
}

function findParameter(
  stages: readonly PipelineStage[],
  option: string,
): { readonly stage: string; readonly parameter: PipelineParameter } | null {
  for (const stage of stages) {
    for (const parameter of stage.parameters) {
      if (parameterOption(stage.id, parameter.key) === option) return { stage: stage.id, parameter };
    }
  }
  return null;
}

/**
 * The changes that `PUT /pipelines/{name}/parameters` can apply alone, or `null`: only stage
 * parameters changed, and the instance is stopped or every changed parameter may change while it
 * runs. Anything else is saved in the configuration and applies when the instance restarts.
 */
export function directParameterChanges(
  stages: readonly PipelineStage[],
  changes: Readonly<Record<string, SettingValue>>,
  state: StandardStateName,
): PipelineParameterChange[] | null {
  const out: PipelineParameterChange[] = [];
  const active = isActive(state);
  for (const [option, value] of Object.entries(changes)) {
    if (!option.startsWith(PARAMETER_PREFIX)) return null;
    const found = findParameter(stages, option);
    if (found === null) return null;
    if (active && !found.parameter.live) return null;
    // A stage parameter is never a set of values (the `choices` fields of task 339).
    if (typeof value === 'object') return null;
    out.push({ stage: found.stage, key: found.parameter.key, value });
  }
  return out.length > 0 ? out : null;
}

/** Where a problem of the server inside an instance (`<name>.source.device`) belongs: the option of its field. */
const PATH_OPTIONS: Readonly<Record<string, string>> = {
  plugin: 'plugin',
  pipeline: 'pipeline',
  source: 'source',
  'source.device': 'source',
  'source.file': 'source',
  satellite: 'satellite',
  autostart: 'start',
  passGate: 'start',
  'passGate.startMarginSeconds': 'passGateStart',
  'passGate.stopMarginSeconds': 'passGateStop',
  'passGate.recordIq': 'recordIq',
};

/**
 * The problems the server found in `pipelines.instances` (by path inside the option) put on the
 * fields of the instance `name`; the problems of other instances and of the entry itself are `rest`.
 */
export function placeInstanceProblems(
  problems: Readonly<Record<string, string>>,
  name: string,
): { readonly details: Record<string, Record<string, string>>; readonly rest: string[] } {
  const details: Record<string, Record<string, string>> = {};
  const rest: string[] = [];
  const prefix = `${name}.`;
  for (const [path, message] of Object.entries(problems)) {
    if (!path.startsWith(prefix)) {
      rest.push(message);
      continue;
    }
    const inner = path.slice(prefix.length);
    const option = PATH_OPTIONS[inner] ?? (inner.startsWith(PARAMETER_PREFIX) ? inner : null);
    if (option === null) {
      rest.push(message);
      continue;
    }
    details[option] ??= { '': message };
  }
  return { details, rest };
}
