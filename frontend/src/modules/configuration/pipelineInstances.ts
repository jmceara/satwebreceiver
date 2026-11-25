// SPDX-License-Identifier: GPL-3.0-or-later

import type { PipelineStage, PluginParameter, PluginPipeline } from '../../api/types';
import { draftKey, parseDraft, type Draft as ParameterDraft, type Problem } from '../pipeline-manager/parameters';

/**
 * The model of `pipelines.instances` as its editor holds it (task 207): one row per instance. No
 * component state and no JSX. Nothing about a plugin is written here: the pipelines, the stages and
 * the parameter descriptors come from the plugin the operator chose.
 */

/** The value of one stage parameter, as the document stores it. */
export type ParameterValue = boolean | number | string;

/** What feeds an instance: a configured receiver or a declared playback file. */
export interface InstanceSource {
  readonly kind: 'device' | 'file';
  /** The device identifier, or the name of the playback file. */
  readonly id: string;
}

/** One instance as the controls hold it. */
export interface InstanceRow {
  readonly name: string;
  readonly plugin: string;
  readonly pipeline: string;
  readonly source: InstanceSource | null;
  /** The satellite profile identifier; empty for none. */
  readonly satellite: string;
  /** The values given, by stage and key; a parameter not listed takes its default. */
  readonly parameters: Readonly<Record<string, Readonly<Record<string, ParameterValue>>>>;
  /** What was typed in the parameters that were edited, by `draftKey`: a number is kept as text while typed. */
  readonly texts: Readonly<Record<string, ParameterDraft>>;
  /** The `draftKey` of the parameters whose text is not a value yet. */
  readonly invalid: readonly string[];
  readonly autostart: boolean;
  /** Started and stopped with the predicted passes of the satellite (task 303); `null` when not gated. */
  readonly passGate: PassGateRow | null;
}

/** The margins of a gated reception, in seconds. */
export interface PassGateRow {
  readonly startMarginSeconds: number;
  readonly stopMarginSeconds: number;
  /** Record the IQ of the receiver while the pass runs (task 310); needs a device source. */
  readonly recordIq: boolean;
}

/** The margin the server takes when none is given, seconds. */
export const DEFAULT_PASS_MARGIN_SECONDS = 60;
/** The largest margin the server accepts, seconds. */
export const MAX_PASS_MARGIN_SECONDS = 900;

/** The pass gate of a stored instance: its margins, the default for one not given. */
function passGateFromJson(value: unknown): PassGateRow | null {
  if (!isRecord(value)) return null;
  const margin = (option: unknown) =>
    typeof option === 'number' && Number.isInteger(option) && option >= 0 ? option : DEFAULT_PASS_MARGIN_SECONDS;
  return {
    startMarginSeconds: margin(value['startMarginSeconds']),
    stopMarginSeconds: margin(value['stopMarginSeconds']),
    recordIq: value['recordIq'] === true,
  };
}

/** The stored form of a gate: `recordIq` is written only when on (the server's default is off). */
function passGateToJson(gate: PassGateRow): Record<string, unknown> {
  const { recordIq, ...margins } = gate;
  return recordIq ? { ...margins, recordIq: true } : margins;
}

/** The most the server accepts for the name of an instance (an identifier). */
export const DEFAULT_NAME_LENGTH = 64;

const isRecord = (value: unknown): value is Record<string, unknown> =>
  typeof value === 'object' && value !== null && !Array.isArray(value);

function isParameterValue(value: unknown): value is ParameterValue {
  return typeof value === 'boolean' || typeof value === 'number' || typeof value === 'string';
}

/** The rows a control shows for the stored object, in the order of the file. */
export function rowsFromJson(value: unknown): InstanceRow[] {
  if (!isRecord(value)) return [];
  return Object.entries(value).map(([name, entry]) => {
    const instance = isRecord(entry) ? entry : {};
    const source = isRecord(instance['source']) ? instance['source'] : {};
    const parameters: Record<string, Record<string, ParameterValue>> = {};
    if (isRecord(instance['parameters'])) {
      for (const [stage, values] of Object.entries(instance['parameters'])) {
        if (!isRecord(values)) continue;
        parameters[stage] = Object.fromEntries(Object.entries(values).filter(([, v]) => isParameterValue(v))) as Record<
          string,
          ParameterValue
        >;
      }
    }
    const text = (option: unknown) => (typeof option === 'string' ? option : '');
    return {
      name,
      plugin: text(instance['plugin']),
      pipeline: text(instance['pipeline']),
      source:
        typeof source['device'] === 'string'
          ? { kind: 'device', id: source['device'] }
          : typeof source['file'] === 'string'
            ? { kind: 'file', id: source['file'] }
            : null,
      satellite: text(instance['satellite']),
      parameters,
      texts: {},
      invalid: [],
      autostart: instance['autostart'] === true,
      passGate: passGateFromJson(instance['passGate']),
    };
  });
}

/** A new row: nothing chosen, started by hand. */
export function emptyRow(): InstanceRow {
  return {
    name: '',
    plugin: '',
    pipeline: '',
    source: null,
    satellite: '',
    parameters: {},
    texts: {},
    invalid: [],
    autostart: false,
    passGate: null,
  };
}

/** A copy of `row` under a free name; it does not start by itself, since it shares the source. */
export function duplicateRow(row: InstanceRow, rows: readonly InstanceRow[], maxLength: number): InstanceRow {
  const used = new Set(rows.map((other) => other.name.trim()));
  const base = row.name.trim();
  let name = '';
  for (let n = 1; n < 1000 && (name === '' || used.has(name)); n += 1) {
    const suffix = n === 1 ? '-copy' : `-copy-${String(n)}`;
    name = `${base.slice(0, Math.max(1, maxLength - suffix.length))}${suffix}`;
  }
  return { ...row, name, autostart: false, passGate: null };
}

/** Why a row cannot be saved as it is. */
export type RowReason =
  | 'missingName'
  | 'duplicateName'
  | 'missingPlugin'
  | 'missingPipeline'
  | 'missingSource'
  | 'badParameter';

/** The first thing that stops a row from being saved. */
export function rowProblem(row: InstanceRow, rows: readonly InstanceRow[], index: number): RowReason | null {
  const name = row.name.trim();
  if (name === '') return 'missingName';
  if (rows.some((other, at) => at !== index && other.name.trim() === name)) return 'duplicateName';
  if (row.plugin === '') return 'missingPlugin';
  if (row.pipeline === '') return 'missingPipeline';
  if (row.source === null || row.source.id === '') return 'missingSource';
  if (row.invalid.length > 0) return 'badParameter';
  return null;
}

/** The object the server stores for these rows; the caller checked them with `rowProblem`. */
export function rowsToJson(rows: readonly InstanceRow[]): Record<string, unknown> {
  return Object.fromEntries(
    rows.map((row) => {
      const parameters = Object.fromEntries(Object.entries(row.parameters).filter(([, values]) => Object.keys(values).length > 0));
      const source = row.source as InstanceSource;
      return [
        row.name.trim(),
        {
          plugin: row.plugin,
          pipeline: row.pipeline,
          source: source.kind === 'device' ? { device: source.id } : { file: source.id },
          satellite: row.satellite === '' ? null : row.satellite,
          parameters,
          autostart: row.autostart,
          ...(row.passGate === null ? {} : { passGate: passGateToJson(row.passGate) }),
        },
      ];
    }),
  );
}

/** The pipelines a plugin declares, by identifier. */
export function pipelineOf(pipelines: readonly PluginPipeline[], id: string): PluginPipeline | null {
  return pipelines.find((pipeline) => pipeline.id === id) ?? null;
}

/** The value in effect for a parameter of a stage: the value given, else the default. */
export function effectiveValue(row: InstanceRow, stage: string, parameter: PluginParameter): ParameterValue {
  return row.parameters[stage]?.[parameter.key] ?? parameter.default;
}

/**
 * The stages of the chosen pipeline in the shape `ParameterFields` renders: the descriptors the
 * plugin declares and, as the value, the one in effect for this instance. A stage whose kind the
 * application has no factory for (`parameters` is `null`) has no parameters to show.
 */
export function stagesOf(row: InstanceRow, pipeline: PluginPipeline): PipelineStage[] {
  return pipeline.stages.map((stage) => ({
    id: stage.id,
    kind: stage.kind,
    name: null,
    version: null,
    state: null,
    parameters: (stage.parameters ?? []).map((parameter) => ({
      ...parameter,
      value: effectiveValue(row, stage.id, parameter),
    })),
  }));
}

/** Whether the row gives a value (other than the default) for a parameter. */
export function isOverridden(row: InstanceRow, stage: string, key: string): boolean {
  return row.parameters[stage] !== undefined && key in row.parameters[stage];
}

/** The row after the operator typed `draft` in a parameter: a value when it reads, else the problem. */
export function withParameterDraft(
  row: InstanceRow,
  stage: string,
  parameter: PluginParameter,
  draft: ParameterDraft,
): InstanceRow {
  const id = draftKey(stage, parameter.key);
  const texts = { ...row.texts, [id]: draft };
  const parsed = parseDraft({ ...parameter, value: parameter.default }, draft);
  if (!parsed.ok) return { ...row, texts, invalid: row.invalid.includes(id) ? row.invalid : [...row.invalid, id] };
  const invalid = row.invalid.filter((key) => key !== id);
  const rest = Object.fromEntries(Object.entries(row.parameters[stage] ?? {}).filter(([key]) => key !== parameter.key));
  // A value equal to the default is not stored: the instance follows the default of the plugin.
  const values = parsed.value === parameter.default ? rest : { ...rest, [parameter.key]: parsed.value };
  return { ...row, texts, invalid, parameters: { ...row.parameters, [stage]: values } };
}

/** The row with one parameter back at its default. */
export function withParameterReset(row: InstanceRow, stage: string, key: string): InstanceRow {
  const id = draftKey(stage, key);
  const rest = Object.fromEntries(Object.entries(row.parameters[stage] ?? {}).filter(([name]) => name !== key));
  return {
    ...row,
    parameters: { ...row.parameters, [stage]: rest },
    texts: Object.fromEntries(Object.entries(row.texts).filter(([name]) => name !== id)),
    invalid: row.invalid.filter((name) => name !== id),
  };
}

/** The problem of each parameter whose text is not a value yet, by `draftKey`, for the form. */
export function parameterProblems(
  row: InstanceRow,
  stages: readonly PipelineStage[],
): ReadonlyMap<string, Problem> {
  const problems = new Map<string, Problem>();
  for (const stage of stages) {
    for (const parameter of stage.parameters) {
      const id = draftKey(stage.id, parameter.key);
      const draft = row.texts[id];
      if (draft === undefined || !row.invalid.includes(id)) continue;
      const parsed = parseDraft(parameter, draft);
      if (!parsed.ok) problems.set(id, parsed.problem);
    }
  }
  return problems;
}

/** The row with the pipeline chosen: parameters and the satellite no longer apply to another plugin or pipeline. */
export function withPlugin(row: InstanceRow, plugin: string): InstanceRow {
  return plugin === row.plugin
    ? row
    : { ...row, plugin, pipeline: '', satellite: '', parameters: {}, texts: {}, invalid: [] };
}

export function withPipeline(row: InstanceRow, pipeline: string): InstanceRow {
  return pipeline === row.pipeline ? row : { ...row, pipeline, parameters: {}, texts: {}, invalid: [] };
}
