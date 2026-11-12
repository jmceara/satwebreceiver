// SPDX-License-Identifier: GPL-3.0-or-later

import type {
  PipelineParameter,
  PipelineParameterChange,
  PipelineStage,
  StandardStateName,
} from '../../api/types';

/** What the operator typed: the text of a number or a text field, the state of a switch or a choice. */
export type Draft = string | boolean;

/** States in which the instance is running or starting: only the live parameters may change. */
const ACTIVE_STATES: readonly StandardStateName[] = ['Initializing', 'Running', 'Warning'];

export function isActive(state: StandardStateName): boolean {
  return ACTIVE_STATES.includes(state);
}

/** A parameter that needs a restart cannot change while the instance runs (the server refuses it). */
export function isLocked(parameter: PipelineParameter, state: StandardStateName): boolean {
  return !parameter.live && isActive(state);
}

export function draftKey(stage: string, key: string): string {
  return `${stage}\u0000${key}`;
}

/** The draft of a parameter that was not edited: its value in effect. */
export function draftOf(parameter: PipelineParameter): Draft {
  return typeof parameter.value === 'number' ? String(parameter.value) : parameter.value;
}

export type Problem = 'notNumber' | 'notWhole' | 'range';

export type Parsed =
  | { readonly ok: true; readonly value: boolean | number | string }
  | { readonly ok: false; readonly problem: Problem };

/**
 * The value a draft stands for, or the first problem a light check finds. The server has the last
 * word; this only spares a request that is certain to be refused.
 */
export function parseDraft(parameter: PipelineParameter, draft: Draft): Parsed {
  const { kind } = parameter;
  switch (kind.type) {
    case 'boolean':
      return { ok: true, value: draft === true };
    case 'enumeration':
    case 'text':
      return { ok: true, value: String(draft) };
    case 'integer':
    case 'float': {
      const text = String(draft).trim();
      const value = Number(text);
      if (text === '' || !Number.isFinite(value)) return { ok: false, problem: 'notNumber' };
      if (kind.type === 'integer' && !Number.isInteger(value)) return { ok: false, problem: 'notWhole' };
      if (value < kind.min || value > kind.max) return { ok: false, problem: 'range' };
      return { ok: true, value };
    }
  }
}

export interface Pending {
  /** Values that differ from the ones in effect, ready to send. */
  readonly changes: readonly PipelineParameterChange[];
  /** Problem of each edited field that cannot be sent, by draft key. */
  readonly problems: ReadonlyMap<string, Problem>;
}

/**
 * What saving would send: the edited fields whose value differs from the one in effect. A field
 * that is locked by the state is left out; a field with a problem blocks the save.
 */
export function pendingChanges(
  stages: readonly PipelineStage[],
  drafts: Readonly<Record<string, Draft>>,
  state: StandardStateName,
): Pending {
  const changes: PipelineParameterChange[] = [];
  const problems = new Map<string, Problem>();
  for (const stage of stages) {
    for (const parameter of stage.parameters) {
      const key = draftKey(stage.id, parameter.key);
      const draft = drafts[key];
      if (draft === undefined || isLocked(parameter, state)) continue;
      const parsed = parseDraft(parameter, draft);
      if (!parsed.ok) {
        problems.set(key, parsed.problem);
      } else if (parsed.value !== parameter.value) {
        changes.push({ stage: stage.id, key: parameter.key, value: parsed.value });
      }
    }
  }
  return { changes, problems };
}
