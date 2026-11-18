// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, Plus, RotateCcw, Sparkles, Trash2 } from 'lucide-react';
import { useId, useState } from 'react';

import type { OperationInfo, ParameterValue } from '../../api/enhancement';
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
export function ChainEditor({ operations, maxSteps, steps, onChange, nextKey, serverProblems, names }: ChainEditorProps) {
  const { t } = useI18n();
  const problemText = useProblemText();
  const adderId = useId();
  const [chosen, setChosen] = useState(operations[0]?.id ?? '');
  const full = steps.length >= maxSteps;

  const setValue = (index: number, name: string, value: ParameterValue) => {
    onChange(steps.map((step, i) => (i === index ? { ...step, values: { ...step.values, [name]: value } } : step)));
  };
  const add = () => {
    const operation = operations.find((candidate) => candidate.id === chosen);
    if (operation !== undefined && !full) onChange([...steps, newStep(nextKey(), operation)]);
  };

  return (
    <Card>
      <CardHeader
        title={t('imageEnhancement.chain.title')}
        subtitle={t('imageEnhancement.chain.subtitle', { used: steps.length, max: maxSteps })}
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
              {t('imageEnhancement.resetToOriginal')}
            </Button>
          ) : undefined
        }
      />
      <CardBody>
        <div className="enhance-add">
          <label className="field-label" htmlFor={adderId}>
            {t('imageEnhancement.chain.operation')}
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
          <Button variant="primary" onClick={add} disabled={full || chosen === ''}>
            <Icon icon={Plus} />
            {t('imageEnhancement.chain.add')}
          </Button>
        </div>
        {full && <p className="enhance-note">{t('imageEnhancement.chain.full', { max: maxSteps })}</p>}
        {serverProblems.general.length > 0 && (
          <ul className="enhance-general-problems" role="alert">
            {serverProblems.general.map((problem: FieldProblem) => (
              <li key={`${problem.field}:${problem.message}`}>{problemText(problem)}</li>
            ))}
          </ul>
        )}
        {steps.length === 0 ? (
          <EmptyState icon={Sparkles} title={t('imageEnhancement.chain.emptyTitle')}>
            {t('imageEnhancement.chain.emptyText')}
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
                        const serverProblem = server?.get(descriptor.name);
                        return (
                          <ParameterField
                            key={descriptor.name}
                            operation={step.id}
                            descriptor={descriptor}
                            value={step.values[descriptor.name]}
                            onChange={(value) => {
                              setValue(index, descriptor.name, value);
                            }}
                            problem={local[descriptor.name] ?? null}
                            serverProblem={serverProblem === undefined ? undefined : problemText(serverProblem)}
                            names={names}
                          />
                        );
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
