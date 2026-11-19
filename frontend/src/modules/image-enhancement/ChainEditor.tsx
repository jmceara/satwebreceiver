// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, Plus, RotateCcw, Sparkles, Trash2 } from 'lucide-react';
import { useId, useState } from 'react';

import { makesColour, type OperationInfo, type ParameterDescriptor, type ParameterValue } from '../../api/enhancement';
import type { FieldProblem } from '../../api/types';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { defaultValues, isDefault, newStep, stepProblems, type EditorStep, type ServerProblems } from './chain';
import { ParameterField } from './ParameterField';
import { CUSTOM, PRESET, TablePicker, pickerKind, type TableCatalog } from './TablePicker';
import { useProblemText } from './problems';
import type { Names } from './useNames';

interface ChainEditorProps {
  readonly operations: readonly OperationInfo[];
  readonly maxSteps: number;
  readonly steps: readonly EditorStep[];
  readonly onChange: (steps: readonly EditorStep[]) => void;
  /** The next key a new step gets. */
  readonly nextKey: () => number;
  readonly serverProblems: ServerProblems;
  readonly names: Names;
  /** The tables the lookup-table, colour-map and gradient steps pick from. */
  readonly catalog: TableCatalog;
  /** Other texts for the heading and the controls, where the chain is one stage of something larger (task 104). */
  readonly labels?: ChainLabels | undefined;
}

/** Texts a screen that edits several chains gives each of them; what is left out is the text of the single chain. */
export interface ChainLabels {
  readonly title: string;
  readonly subtitle: string;
  readonly operation: string;
  readonly add: string;
  readonly reset: string;
  readonly emptyTitle: string;
  readonly emptyText: string;
}

function move<T>(items: readonly T[], from: number, to: number): T[] {
  const copy = [...items];
  const [item] = copy.splice(from, 1);
  if (item !== undefined) copy.splice(to, 0, item);
  return copy;
}

/**
 * The operation chain: the steps in the order they are applied, each with the form its descriptors build.
 * The operator adds an operation, moves it up or down, resets or removes it. An empty chain is the untouched
 * original. The problems the browser finds (a value outside the descriptor) and those the server names (by step
 * and parameter) show next to the step and the parameter they belong to.
 */
export function ChainEditor({ operations, maxSteps, steps, onChange, nextKey, serverProblems, names, catalog, labels }: ChainEditorProps) {
  const { t } = useI18n();
  const problemText = useProblemText();
  const adderId = useId();
  const closedId = useId();
  const [chosen, setChosen] = useState(operations[0]?.id ?? '');
  const full = steps.length >= maxSteps;
  // A step that makes a colour image is the last: the server refuses a step after it.
  const colourMade = makesColour(operations, steps);
  // Only a step that takes a colour image (the annotation band of task 248) can follow it.
  const closed = colourMade && operations.find((candidate) => candidate.id === chosen)?.channels !== 'any';

  const setValues = (index: number, changes: Readonly<Record<string, ParameterValue>>) => {
    onChange(steps.map((step, i) => (i === index ? { ...step, values: { ...step.values, ...changes } } : step)));
  };
  const add = () => {
    const operation = operations.find((candidate) => candidate.id === chosen);
    if (operation !== undefined && !full && !closed) onChange([...steps, newStep(nextKey(), operation)]);
  };

  return (
    <Card>
      <CardHeader
        title={labels?.title ?? t('imageEnhancement.chain.title')}
        subtitle={labels?.subtitle ?? t('imageEnhancement.chain.subtitle', { used: steps.length, max: maxSteps })}
        actions={
          steps.length > 0 ? (
            <Button
              variant="secondary"
              size="small"
              onClick={() => {
                onChange([]);
              }}
            >
              <Icon icon={RotateCcw} />
              {labels?.reset ?? t('imageEnhancement.resetToOriginal')}
            </Button>
          ) : undefined
        }
      />
      <CardBody>
        <div className="enhance-add">
          <label className="field-label" htmlFor={adderId}>
            {labels?.operation ?? t('imageEnhancement.chain.operation')}
          </label>
          <Select
            id={adderId}
            value={chosen}
            onChange={(event) => {
              setChosen(event.target.value);
            }}
          >
            {operations.map((operation) => (
              <option key={operation.id} value={operation.id}>
                {names.operation(operation.id)}
              </option>
            ))}
          </Select>
          <Button variant="primary" onClick={add} disabled={full || closed || chosen === ''} aria-describedby={closed ? closedId : undefined}>
            <Icon icon={Plus} />
            {labels?.add ?? t('imageEnhancement.chain.add')}
          </Button>
        </div>
        {full && <p className="enhance-note">{t('imageEnhancement.chain.full', { max: maxSteps })}</p>}
        {closed && (
          <p id={closedId} className="enhance-note">
            {t('imageEnhancement.chain.afterColour')}
          </p>
        )}
        {serverProblems.general.length > 0 && (
          <ul className="enhance-general-problems" role="alert">
            {serverProblems.general.map((problem: FieldProblem) => (
              <li key={`${problem.field}:${problem.message}`}>{problemText(problem)}</li>
            ))}
          </ul>
        )}
        {steps.length === 0 ? (
          <EmptyState icon={Sparkles} title={labels?.emptyTitle ?? t('imageEnhancement.chain.emptyTitle')}>
            {labels?.emptyText ?? t('imageEnhancement.chain.emptyText')}
          </EmptyState>
        ) : (
          <ol className="enhance-steps">
            {steps.map((step, index) => {
              const operation = operations.find((candidate) => candidate.id === step.id);
              if (operation === undefined) return null;
              const name = names.operation(step.id);
              const local = stepProblems(operation, step);
              const server = serverProblems.steps.get(index);
              const stepProblem = server?.get('');
              const description = names.description(step.id);
              const tableKind = pickerKind(operation);
              return (
                <li key={step.key} className="enhance-step" data-step={index}>
                  <div className="enhance-step-head">
                    <h3 className="enhance-step-title">
                      <span className="enhance-step-number">{index + 1}.</span> {name}
                    </h3>
                    <div className="enhance-step-actions">
                      <IconButton
                        label={t('imageEnhancement.chain.moveUp', { name })}
                        disabled={index === 0}
                        onClick={() => {
                          onChange(move(steps, index, index - 1));
                        }}
                      >
                        <Icon icon={ArrowUp} />
                      </IconButton>
                      <IconButton
                        label={t('imageEnhancement.chain.moveDown', { name })}
                        disabled={index === steps.length - 1}
                        onClick={() => {
                          onChange(move(steps, index, index + 1));
                        }}
                      >
                        <Icon icon={ArrowDown} />
                      </IconButton>
                      <IconButton
                        label={t('imageEnhancement.chain.resetStep', { name })}
                        disabled={isDefault(operation, step)}
                        onClick={() => {
                          onChange(steps.map((s, i) => (i === index ? { ...s, values: defaultValues(operation) } : s)));
                        }}
                      >
                        <Icon icon={RotateCcw} />
                      </IconButton>
                      <IconButton
                        label={t('imageEnhancement.chain.remove', { name })}
                        tone="danger"
                        onClick={() => {
                          onChange(steps.filter((_, i) => i !== index));
                        }}
                      >
                        <Icon icon={Trash2} />
                      </IconButton>
                    </div>
                  </div>
                  {description !== null && <p className="enhance-step-description">{description}</p>}
                  {operation.channels === 'grayToColor' && <p className="enhance-note">{t('imageEnhancement.chain.makesColour')}</p>}
                  {stepProblem !== undefined && (
                    <p className="field-error" role="alert">
                      {problemText(stepProblem)}
                    </p>
                  )}
                  {operation.parameters.length === 0 ? (
                    <p className="enhance-note">{t('imageEnhancement.chain.noParameters')}</p>
                  ) : (
                    <div className="enhance-parameters">
                      {operation.parameters.map((descriptor) => {
                        const field = (shown: ParameterDescriptor) => {
                          const serverProblem = server?.get(shown.name);
                          return (
                            <ParameterField
                              key={shown.name}
                              operation={step.id}
                              descriptor={shown}
                              value={step.values[shown.name]}
                              onChange={(value) => {
                                setValues(index, { [shown.name]: value });
                              }}
                              problem={local[shown.name] ?? null}
                              serverProblem={serverProblem === undefined ? undefined : problemText(serverProblem)}
                              names={names}
                            />
                          );
                        };
                        // A table step shows its picker where the preset is, and holds the text inside it.
                        if (tableKind !== null) {
                          if (descriptor.name === CUSTOM) return null;
                          if (descriptor.name === PRESET) {
                            const problem = server?.get(PRESET) ?? server?.get(CUSTOM);
                            return (
                              <TablePicker
                                key={descriptor.name}
                                operation={operation}
                                kind={tableKind}
                                values={step.values}
                                onChange={(changes) => {
                                  setValues(index, changes);
                                }}
                                catalog={catalog}
                                names={names}
                                serverProblem={problem === undefined ? undefined : problemText(problem)}
                                tooLong={local[CUSTOM] === 'range'}
                                field={field}
                              />
                            );
                          }
                        }
                        return field(descriptor);
                      })}
                    </div>
                  )}
                </li>
              );
            })}
          </ol>
        )}
      </CardBody>
    </Card>
  );
}
