// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The operation chain of the Image Enhancement screen (task 096): pure functions over the descriptors
 * the server sends. Nothing here knows an operation by name: the forms, the defaults and the checks come
 * from the descriptors, so an operation a later task adds needs no change here.
 *
 * An integer parameter is stored as the server stores it; its `scale` only changes how it is shown
 * (a `scale` of 100 shows 2000 as 20.00).
 */
import type { ChainStep, OperationInfo, ParameterDescriptor, ParameterValue } from '../../api/enhancement';
import type { FieldProblem } from '../../api/types';

/** A step in the editor: the operation, its values and a key that identifies it while the list is edited. */
export interface EditorStep {
  readonly key: number;
  readonly id: string;
  readonly values: Readonly<Record<string, ParameterValue>>;
}

/** What is wrong with a value, from the descriptor alone. */
export type ValueProblem = 'type' | 'range';

/** The value a parameter has when nothing is changed; a text parameter is empty. */
export function defaultOf(parameter: ParameterDescriptor): ParameterValue {
  return parameter.type === 'text' ? '' : parameter.default;
}

/** The values every parameter of `operation` has when nothing is changed. */
export function defaultValues(operation: OperationInfo): Record<string, ParameterValue> {
  return Object.fromEntries(operation.parameters.map((parameter) => [parameter.name, defaultOf(parameter)]));
}

export function newStep(key: number, operation: OperationInfo): EditorStep {
  return { key, id: operation.id, values: defaultValues(operation) };
}

/** Whether every parameter has its default value. */
export function isDefault(operation: OperationInfo, step: EditorStep): boolean {
  return operation.parameters.every((parameter) => step.values[parameter.name] === defaultOf(parameter));
}

/** What is wrong with `value` for `parameter`, or `null`. The server checks the same and more (a black point above the white point). */
export function checkValue(parameter: ParameterDescriptor, value: ParameterValue | undefined): ValueProblem | null {
  switch (parameter.type) {
    case 'integer':
      if (typeof value !== 'number' || !Number.isInteger(value)) return 'type';
      return value < parameter.min || value > parameter.max ? 'range' : null;
    case 'boolean':
      return typeof value === 'boolean' ? null : 'type';
    case 'choice':
      return typeof value === 'string' && parameter.options.includes(value) ? null : 'range';
    case 'text':
      if (typeof value !== 'string') return 'type';
      return value.length > parameter.maxLength ? 'range' : null;
  }
}

/** The problems of one step by parameter name. */
export function stepProblems(operation: OperationInfo, step: EditorStep): Readonly<Record<string, ValueProblem>> {
  const found: Record<string, ValueProblem> = {};
  for (const parameter of operation.parameters) {
    const problem = checkValue(parameter, step.values[parameter.name]);
    if (problem !== null) found[parameter.name] = problem;
  }
  return found;
}

/** The chain the API reads: every parameter present, the version of the operation as the server announced it. */
export function chainBody(steps: readonly EditorStep[], operations: readonly OperationInfo[]): ChainStep[] {
  return steps.flatMap((step) => {
    const operation = operations.find((candidate) => candidate.id === step.id);
    if (operation === undefined) return [];
    return [{ id: step.id, version: operation.version, parameters: { ...step.values } }];
  });
}

/**
 * Steps for a chain read from a stored version. A step whose operation this server does not know is left
 * out and counted, so the screen can say so instead of loading a different chain silently.
 */
export function stepsFromChain(
  chain: readonly ChainStep[],
  operations: readonly OperationInfo[],
  firstKey: number,
): { readonly steps: EditorStep[]; readonly skipped: number } {
  const steps: EditorStep[] = [];
  let skipped = 0;
  for (const item of chain) {
    const operation = operations.find((candidate) => candidate.id === item.id);
    if (operation === undefined) {
      skipped += 1;
      continue;
    }
    steps.push({ key: firstKey + steps.length, id: item.id, values: { ...defaultValues(operation), ...item.parameters } });
  }
  return { steps, skipped };
}

/** Whether two chains are the same steps with the same values, in the same order. */
export function sameChain(a: readonly ChainStep[], b: readonly ChainStep[]): boolean {
  return JSON.stringify(a) === JSON.stringify(b);
}

// ---- the display of a scaled integer ----------------------------------------------------------------------------

/** How many decimals a `scale` shows: 100 shows 2, 1 shows 0. */
export function decimalsOf(scale: number): number {
  return Math.max(0, Math.round(Math.log10(scale)));
}

/** The value the operator reads: `value / scale`. */
export function toDisplay(value: number, scale: number): number {
  return value / scale;
}

/**
 * The integer a text the operator typed stands for, or `null` when it is not a number. A decimal comma is accepted;
 * more decimals than the scale holds are rounded.
 */
export function fromDisplay(text: string, scale: number): number | null {
  const cleaned = text.trim().replace(',', '.');
  if (!/^[+-]?(\d+\.?\d*|\.\d+)$/.test(cleaned)) return null;
  const value = Number(cleaned);
  return Number.isFinite(value) ? Math.round(value * scale) : null;
}

// ---- the problems the server names -----------------------------------------------------------------------------

/** Where the server's field path points: the whole chain, one step, or one parameter of a step. */
export type FieldTarget =
  | { readonly kind: 'chain' }
  | { readonly kind: 'step'; readonly step: number }
  | { readonly kind: 'parameter'; readonly step: number; readonly parameter: string }
  | { readonly kind: 'other'; readonly field: string };

const STEP_PATH = /^chain\[(\d+)\](?:\.(id|version)|\.parameters\.([A-Za-z0-9]+))?$/;

/** Reads a field path of an `image.invalid_chain` error (`chain[1].parameters.blackPoint`). */
export function fieldTarget(field: string): FieldTarget {
  if (field === 'chain') return { kind: 'chain' };
  const match = STEP_PATH.exec(field);
  if (match === null) return { kind: 'other', field };
  const step = Number(match[1]);
  const parameter = match[3];
  return parameter === undefined ? { kind: 'step', step } : { kind: 'parameter', step, parameter };
}

/** The problems of an answer sorted by where they belong. */
export interface ServerProblems {
  /** Problems of the chain as a whole or of anything this screen has no place for. */
  readonly general: readonly FieldProblem[];
  /** By step position, then `''` for the step itself or the parameter name. */
  readonly steps: ReadonlyMap<number, ReadonlyMap<string, FieldProblem>>;
}

export const NO_PROBLEMS: ServerProblems = { general: [], steps: new Map() };

export function sortProblems(fields: readonly FieldProblem[]): ServerProblems {
  const general: FieldProblem[] = [];
  const steps = new Map<number, Map<string, FieldProblem>>();
  for (const problem of fields) {
    const target = fieldTarget(problem.field);
    if (target.kind === 'chain' || target.kind === 'other') {
      general.push(problem);
      continue;
    }
    const slot = steps.get(target.step) ?? new Map<string, FieldProblem>();
    steps.set(target.step, slot);
    const name = target.kind === 'parameter' ? target.parameter : '';
    if (!slot.has(name)) slot.set(name, problem);
  }
  return { general, steps };
}
