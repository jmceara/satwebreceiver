// SPDX-License-Identifier: GPL-3.0-or-later

import { CircleAlert, FolderPlus, Plus, Trash2 } from 'lucide-react';
import { useId, type Dispatch } from 'react';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { IconButton } from '../../components/IconButton';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Textarea } from '../../components/Textarea';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import {
  countConditions,
  groupDepth,
  newCondition,
  emptyGroup,
  operatorClass,
  type DraftCondition,
  type DraftGroup,
  type FilterAction,
} from './filterTree';
import type { CatalogField, CatalogLimits, CatalogSource } from './textSearchApi';
import { useFieldLabel } from './labels';

interface BuilderProps {
  readonly root: DraftGroup;
  readonly dispatch: Dispatch<FilterAction>;
  readonly source: CatalogSource;
  readonly limits: CatalogLimits;
  /** The problem of each condition, translated, by the identifier of the condition. */
  readonly problems: Readonly<Record<string, string>>;
}

interface Shared extends BuilderProps {
  readonly fields: readonly CatalogField[];
  readonly conditions: number;
  readonly depth: number;
}

/** The text of an operator of the catalogue; an operator the interface has no name for is shown as it is. */
export function useOperatorLabel(): (operator: string) => string {
  const { t, has } = useI18n();
  return (operator) => (has(`textSearch.operator.${operator}`) ? t(`textSearch.operator.${operator}` as TranslationKey) : operator);
}

function ConditionValue({ condition, field, problem, ids, dispatch, describedBy }: {
  readonly condition: DraftCondition;
  readonly field: CatalogField;
  readonly problem: string | undefined;
  readonly ids: string;
  readonly dispatch: Dispatch<FilterAction>;
  readonly describedBy: string | undefined;
}) {
  const { t } = useI18n();
  const cls = operatorClass(condition.operator);
  if (cls === 'none') return null;
  const invalid = problem === undefined ? undefined : true;
  const set = (value: string) => {
    dispatch({ type: 'setValue', id: condition.id, value });
  };
  const set2 = (value: string) => {
    dispatch({ type: 'setValue2', id: condition.id, value });
  };

  if (cls === 'list') {
    if (field.type === 'enum') {
      return (
        <fieldset className="ts-values" aria-describedby={describedBy} aria-invalid={invalid}>
          <legend className="visually-hidden">{t('textSearch.builder.values')}</legend>
          {field.values.map((value) => (
            <label key={value} className="ts-check">
              <input
                type="checkbox"
                checked={condition.list.includes(value)}
                onChange={(event) => {
                  dispatch({
                    type: 'setList',
                    id: condition.id,
                    list: event.target.checked ? [...condition.list, value] : condition.list.filter((v) => v !== value),
                  });
                }}
              />
              {value}
            </label>
          ))}
        </fieldset>
      );
    }
    return (
      <Textarea
        rows={3}
        aria-label={t('textSearch.builder.valueList')}
        aria-describedby={describedBy}
        aria-invalid={invalid}
        placeholder={t('textSearch.builder.listPlaceholder')}
        value={condition.list.join('\n')}
        onChange={(event) => {
          dispatch({ type: 'setList', id: condition.id, list: event.target.value.split('\n') });
        }}
      />
    );
  }

  const control = (value: string, change: (value: string) => void, label: string, id: string) => {
    const common = { id, 'aria-label': label, 'aria-describedby': describedBy, 'aria-invalid': invalid } as const;
    switch (field.type) {
      case 'enum':
        return (
          <Select {...common} value={value} onChange={(event) => { change(event.target.value); }}>
            {field.values.map((v) => (
              <option key={v} value={v}>
                {v}
              </option>
            ))}
          </Select>
        );
      case 'boolean':
        return (
          <Select {...common} value={value} onChange={(event) => { change(event.target.value); }}>
            <option value="true">{t('textSearch.builder.yes')}</option>
            <option value="false">{t('textSearch.builder.no')}</option>
          </Select>
        );
      case 'datetime':
        return (
          <Input
            {...common}
            type="datetime-local"
            step={1}
            value={value}
            onChange={(event) => {
              change(event.target.value);
            }}
          />
        );
      case 'integer':
      case 'decimal':
        return (
          <Input
            {...common}
            type="text"
            inputMode={field.type === 'integer' ? 'numeric' : 'decimal'}
            value={value}
            onChange={(event) => {
              change(event.target.value);
            }}
          />
        );
      default:
        return (
          <Input
            {...common}
            type="text"
            value={value}
            onChange={(event) => {
              change(event.target.value);
            }}
          />
        );
    }
  };

  if (cls === 'range') {
    return (
      <span className="ts-range">
        {control(condition.value, set, t('textSearch.builder.from'), `${ids}-v`)}
        <span aria-hidden="true">–</span>
        {control(condition.value2, set2, t('textSearch.builder.to'), `${ids}-v2`)}
      </span>
    );
  }
  return control(condition.value, set, t('textSearch.builder.value'), `${ids}-v`);
}

function ConditionRow({ condition, index, shared }: { readonly condition: DraftCondition; readonly index: number; readonly shared: Shared }) {
  const { t } = useI18n();
  const label = useFieldLabel();
  const operatorLabel = useOperatorLabel();
  const ids = useId();
  const field = shared.fields.find((f) => f.key === condition.field) ?? shared.fields[0];
  if (field === undefined) return null;
  const problem = shared.problems[condition.id];
  const problemId = `${ids}-problem`;
  const helpId = `${ids}-help`;
  const helps = field.key === 'text' && condition.operator === 'match';
  const describedBy = [problem !== undefined && problemId, helps && helpId].filter((x): x is string => x !== false).join(' ') || undefined;
  return (
    <li className="ts-condition">
      <div role="group" aria-label={t('textSearch.builder.conditionN', { n: index + 1 })}>
      <div className="ts-condition-row">
        <Select
          aria-label={t('textSearch.builder.field')}
          value={condition.field}
          onChange={(event) => {
            const next = shared.fields.find((f) => f.key === event.target.value);
            if (next !== undefined) shared.dispatch({ type: 'setField', id: condition.id, field: next, previous: field });
          }}
        >
          {shared.fields.map((f) => (
            <option key={f.key} value={f.key}>
              {label(f)}
            </option>
          ))}
        </Select>
        <Select
          aria-label={t('textSearch.builder.operator')}
          value={condition.operator}
          onChange={(event) => {
            shared.dispatch({ type: 'setOperator', id: condition.id, operator: event.target.value, field });
          }}
        >
          {field.operators.map((op) => (
            <option key={op} value={op}>
              {operatorLabel(op)}
            </option>
          ))}
        </Select>
        <div className="ts-value">
          <ConditionValue
            condition={condition}
            field={field}
            problem={problem}
            ids={ids}
            dispatch={shared.dispatch}
            describedBy={describedBy}
          />
        </div>
        <IconButton
          label={t('textSearch.builder.removeCondition', { n: index + 1 })}
          tone="danger"
          onClick={() => {
            shared.dispatch({ type: 'remove', id: condition.id });
          }}
        >
          <Icon icon={Trash2} />
        </IconButton>
      </div>
      {helps && (
        <p className="field-help" id={helpId}>
          {t('textSearch.builder.matchHelp')}
        </p>
      )}
      {problem !== undefined && (
        <p className="field-error" id={problemId}>
          <Icon icon={CircleAlert} />
          {problem}
        </p>
      )}
      </div>
    </li>
  );
}

function GroupView({ group, level, shared }: { readonly group: DraftGroup; readonly level: number; readonly shared: Shared }) {
  const { t } = useI18n();
  const ids = useId();
  const canAddCondition = shared.conditions < shared.limits.maxConditions;
  // A condition sits one level below its group, and the API allows `maxDepth` levels in all.
  const canAddGroup = level + 2 <= shared.limits.maxDepth;
  const first = shared.fields[0];
  const conditionIds = group.children.filter((child) => child.kind === 'condition').map((child) => child.id);
  return (
    <div className={level === 1 ? 'ts-group ts-root' : 'ts-group'} role="group" aria-label={level === 1 ? t('textSearch.builder.rootGroup') : t('textSearch.builder.subgroup', { level })}>
      <div className="ts-group-head">
        <label htmlFor={`${ids}-op`}>{t('textSearch.builder.combine')}</label>
        <Select
          id={`${ids}-op`}
          value={group.op}
          onChange={(event) => {
            shared.dispatch({ type: 'setOp', group: group.id, op: event.target.value === 'or' ? 'or' : 'and' });
          }}
        >
          <option value="and">{t('textSearch.builder.all')}</option>
          <option value="or">{t('textSearch.builder.any')}</option>
        </Select>
        <label className="ts-check">
          <input
            type="checkbox"
            checked={group.not}
            onChange={(event) => {
              shared.dispatch({ type: 'setNot', group: group.id, not: event.target.checked });
            }}
          />
          {t('textSearch.builder.negate')}
        </label>
        {level > 1 && (
          <IconButton
            label={t('textSearch.builder.removeGroup')}
            tone="danger"
            onClick={() => {
              shared.dispatch({ type: 'remove', id: group.id });
            }}
          >
            <Icon icon={Trash2} />
          </IconButton>
        )}
      </div>
      {group.children.length === 0 ? (
        <p className="ts-empty-group">{t('textSearch.builder.emptyGroup')}</p>
      ) : (
        <ul className="ts-children">
          {group.children.map((child) => {
            if (child.kind === 'group') {
              return (
                <li key={child.id}>
                  <GroupView group={child} level={level + 1} shared={shared} />
                </li>
              );
            }
            return <ConditionRow key={child.id} condition={child} index={conditionIds.indexOf(child.id)} shared={shared} />;
          })}
        </ul>
      )}
      <div className="ts-group-actions">
        <Button
          size="small"
          disabled={!canAddCondition || first === undefined}
          title={canAddCondition ? undefined : t('textSearch.builder.tooManyConditions', { count: shared.limits.maxConditions })}
          onClick={() => {
            if (first !== undefined) shared.dispatch({ type: 'addCondition', group: group.id, condition: newCondition(first) });
          }}
        >
          <Icon icon={Plus} />
          {t('textSearch.builder.addCondition')}
        </Button>
        <Button
          size="small"
          disabled={!canAddGroup}
          title={canAddGroup ? undefined : t('textSearch.builder.tooDeep', { count: shared.limits.maxDepth })}
          onClick={() => {
            shared.dispatch({ type: 'addGroup', group: group.id, child: emptyGroup(group.op === 'and' ? 'or' : 'and') });
          }}
        >
          <Icon icon={FolderPlus} />
          {t('textSearch.builder.addGroup')}
        </Button>
      </div>
    </div>
  );
}

/**
 * The visual builder of the composite filter (task 379): nested groups, each with its own *all* (AND)
 * or *any* (OR) and an optional negation, and conditions made of a field of the catalogue, an operator
 * of its type and a value of its type. It is a controlled component over the reducer of
 * `filterTree.ts`; every control is a native, labelled one, so the keyboard and the assistive
 * technology work as they do on any form, and a problem is written next to its condition and linked
 * to its control.
 */
export function FilterBuilder(props: BuilderProps) {
  const fields = props.source.fields.filter((f) => f.filterable);
  const shared: Shared = {
    ...props,
    fields,
    conditions: countConditions(props.root),
    depth: groupDepth(props.root),
  };
  return <GroupView group={props.root} level={1} shared={shared} />;
}
