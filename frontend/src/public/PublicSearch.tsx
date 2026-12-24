// SPDX-License-Identifier: GPL-3.0-or-later

import { Filter, Plus, Search, Trash2, X } from 'lucide-react';
import { useId, useMemo, useState, type SyntheticEvent } from 'react';

import type { PublicSearchCatalog, PublicSelector } from '../api/publicGallery';
import { Button } from '../components/Button';
import { Icon } from '../components/Icon';
import { cx } from '../components/cx';
import type { TranslationKey } from '../i18n/catalog';
import { useI18n } from '../i18n/useI18n';
import { selectorName } from './naming';
import {
  builderLimits,
  charCount,
  composeFilter,
  countConditions,
  depthOfGroup,
  emptyGroup,
  invalidConditions,
  newCondition,
  summary,
  toApi,
  updateNode,
  type BuilderLimits,
  type Choices,
  type ConditionDraft,
  type GroupDraft,
  type Join,
  type NodeDraft,
} from './searchTree';

/** What the visitor applied: the text over the titles and the filter tree. */
export interface AppliedSearch {
  readonly text: string;
  readonly tree: GroupDraft;
}

export const NO_SEARCH: AppliedSearch = { text: '', tree: emptyGroup() };

/** Whether the search holds anything to look for. */
export function isSearching(applied: AppliedSearch): boolean {
  return applied.text.trim() !== '' || countConditions(applied.tree) > 0;
}

const FIELD_LABELS: Readonly<Record<string, TranslationKey>> = {
  kind: 'publicGallery.search.fieldKind',
  product: 'publicGallery.search.fieldProduct',
  satellite: 'publicGallery.search.fieldSatellite',
  channel: 'publicGallery.search.fieldChannel',
  region: 'publicGallery.search.fieldRegion',
  rule: 'publicGallery.search.fieldRule',
  time: 'publicGallery.search.fieldTime',
  title: 'publicGallery.search.fieldTitle',
};

const OPERATOR_LABELS: Readonly<Record<string, TranslationKey>> = {
  eq: 'publicGallery.search.opEq',
  in: 'publicGallery.search.opIn',
  contains: 'publicGallery.search.opContains',
  between: 'publicGallery.search.opBetween',
};

/** The values a field offers as a list. */
function useChoices(catalog: PublicSearchCatalog, products: readonly PublicSelector[]): Choices {
  return useMemo(() => {
    const kinds = catalog.fields.find((f) => f.field === 'kind')?.values ?? ['image', 'animation'];
    const selectors = products.map((p) => p.selector);
    return (field: string) => (field === 'kind' ? kinds : field === 'product' ? selectors : undefined);
  }, [catalog, products]);
}

/** The words of the summary line, in the language of the page. */
function useWords(products: readonly PublicSelector[]) {
  const { t, language } = useI18n();
  return useMemo(
    () => ({
      field: (field: string) => {
        const key = FIELD_LABELS[field];
        return key === undefined ? field : t(key);
      },
      operator: (_field: string, operator: string) => {
        const key = OPERATOR_LABELS[operator];
        return key === undefined ? operator : t(key);
      },
      value: (field: string, value: string) => {
        if (field === 'kind') return value === 'animation' ? t('publicGallery.search.kindAnimation') : t('publicGallery.search.kindImage');
        if (field === 'product') {
          const selector = products.find((p) => p.selector === value);
          return selector === undefined ? value : selectorName(selector, t);
        }
        return value;
      },
      and: t('publicGallery.search.and'),
      or: t('publicGallery.search.or'),
      day: (day: string) => new Intl.DateTimeFormat(language, { day: 'numeric', month: 'short', year: 'numeric', timeZone: 'UTC' }).format(Date.parse(`${day}T12:00:00Z`)),
    }),
    [t, language, products],
  );
}

/** The readable line of an applied search; `null` when there is none. */
export function useSearchSummary(applied: AppliedSearch, catalog: PublicSearchCatalog | undefined, products: readonly PublicSelector[]): string | null {
  const words = useWords(products);
  const choices = useChoices(catalog ?? { fields: [], limits: NO_LIMITS }, products);
  if (catalog === undefined || !isSearching(applied)) return null;
  const limits = builderLimits(catalog.limits);
  const text = applied.text.trim();
  const node = composeFilter(toApi(applied.tree, choices, limits), text === '' ? [] : [{ field: 'title', operator: 'contains', value: text }]);
  return node === undefined ? null : summary(node, words);
}

const NO_LIMITS = {
  maxDepth: 3,
  maxConditions: 12,
  maxInValues: 20,
  maxPageSize: 60,
  defaultPageSize: 24,
  maxResults: 1000,
  minContainsChars: 2,
  maxValueBytes: 128,
  maxBodyBytes: 8192,
} as const;

interface ConditionRowProps {
  readonly condition: ConditionDraft;
  readonly catalog: PublicSearchCatalog;
  readonly products: readonly PublicSelector[];
  readonly choices: Choices;
  readonly invalid: boolean;
  readonly onChange: (next: ConditionDraft) => void;
  readonly onRemove: () => void;
}

function ConditionRow({ condition, catalog, products, choices, invalid, onChange, onRemove }: ConditionRowProps) {
  const { t, language } = useI18n();
  const words = useWords(products);
  const entry = catalog.fields.find((f) => f.field === condition.field);
  const operators = entry?.operators ?? [];
  const listed = choices(condition.field);
  const label = (field: string) => words.field(field);
  const set = (change: Partial<ConditionDraft>) => {
    onChange({ ...condition, ...change });
  };
  const describedBy = invalid ? `pg-cond-${String(condition.id)}-error` : undefined;
  let value;
  if (condition.operator === 'between') {
    value = (
      <span className="pg-cond-pair">
        <input
          type="date"
          className="pg-input"
          lang={language}
          aria-label={t('publicGallery.search.from')}
          aria-invalid={invalid}
          aria-describedby={describedBy}
          value={condition.from}
          onChange={(event) => {
            set({ from: event.target.value });
          }}
        />
        <input
          type="date"
          className="pg-input"
          lang={language}
          aria-label={t('publicGallery.search.to')}
          aria-invalid={invalid}
          aria-describedby={describedBy}
          value={condition.to}
          onChange={(event) => {
            set({ to: event.target.value });
          }}
        />
      </span>
    );
  } else if (listed !== undefined && condition.operator === 'in') {
    value = (
      <fieldset className="pg-cond-picks" aria-invalid={invalid} aria-describedby={describedBy}>
        <legend className="pg-sr">{t('publicGallery.search.value')}</legend>
        {listed.map((option) => (
          <label key={option} className="pg-check">
            <input
              type="checkbox"
              checked={condition.picks.includes(option)}
              onChange={(event) => {
                set({ picks: event.target.checked ? [...condition.picks, option] : condition.picks.filter((p) => p !== option) });
              }}
            />
            <span>{words.value(condition.field, option)}</span>
          </label>
        ))}
      </fieldset>
    );
  } else if (listed !== undefined) {
    value = (
      <select
        className="pg-select"
        aria-label={t('publicGallery.search.value')}
        aria-invalid={invalid}
        aria-describedby={describedBy}
        value={condition.picks[0] ?? ''}
        onChange={(event) => {
          set({ picks: event.target.value === '' ? [] : [event.target.value] });
        }}
      >
        <option value="">{t('publicGallery.search.choose')}</option>
        {listed.map((option) => (
          <option key={option} value={option}>
            {words.value(condition.field, option)}
          </option>
        ))}
      </select>
    );
  } else {
    value = (
      <input
        type="text"
        className="pg-input"
        aria-label={condition.operator === 'in' ? t('publicGallery.search.valueList') : t('publicGallery.search.value')}
        placeholder={condition.operator === 'in' ? t('publicGallery.search.valueList') : undefined}
        aria-invalid={invalid}
        aria-describedby={describedBy}
        maxLength={256}
        value={condition.text}
        onChange={(event) => {
          set({ text: event.target.value });
        }}
      />
    );
  }
  return (
    <li className={cx('pg-cond', invalid && 'is-invalid')}>
      <select
        className="pg-select"
        aria-label={t('publicGallery.search.field')}
        value={condition.field}
        onChange={(event) => {
          const next = catalog.fields.find((f) => f.field === event.target.value);
          onChange({ ...newCondition(event.target.value, next?.operators[0] ?? 'eq'), id: condition.id });
        }}
      >
        {catalog.fields.map((f) => (
          <option key={f.field} value={f.field}>
            {label(f.field)}
          </option>
        ))}
      </select>
      <select
        className="pg-select"
        aria-label={t('publicGallery.search.operator')}
        value={condition.operator}
        onChange={(event) => {
          set({ operator: event.target.value, text: '', picks: [], from: '', to: '' });
        }}
      >
        {operators.map((operator) => (
          <option key={operator} value={operator}>
            {words.operator(condition.field, operator)}
          </option>
        ))}
      </select>
      {value}
      <button type="button" className="pg-icon-button" aria-label={t('publicGallery.search.removeCondition')} title={t('publicGallery.search.removeCondition')} onClick={onRemove}>
        <Icon icon={Trash2} />
      </button>
      {invalid && (
        <span id={describedBy} className="pg-cond-error" role="alert">
          {t('publicGallery.search.conditionInvalid', { min: catalog.limits.minContainsChars, max: catalog.limits.maxInValues })}
        </span>
      )}
    </li>
  );
}

interface GroupViewProps {
  readonly root: GroupDraft;
  readonly group: GroupDraft;
  readonly catalog: PublicSearchCatalog;
  readonly products: readonly PublicSelector[];
  readonly choices: Choices;
  readonly limits: BuilderLimits;
  readonly invalid: ReadonlySet<number>;
  readonly onChange: (next: GroupDraft) => void;
}

function GroupView({ root, group, catalog, products, choices, limits, invalid, onChange }: GroupViewProps) {
  const { t } = useI18n();
  const heading = useId();
  const depth = depthOfGroup(root, group.id);
  const conditions = countConditions(root);
  const canAddCondition = conditions < limits.maxConditions;
  const canAddGroup = depth < limits.maxDepth && canAddCondition;
  const edit = (id: number, change: (node: NodeDraft) => NodeDraft | null) => {
    onChange(updateNode(root, id, change));
  };
  const firstField = catalog.fields[0];
  return (
    <div className="pg-group" role="group" aria-labelledby={heading}>
      <div className="pg-group-head">
        <label id={heading} className="pg-group-match">
          <span>{t('publicGallery.search.match')}</span>
          <select
            className="pg-select"
            value={group.op}
            onChange={(event) => {
              const op: Join = event.target.value === 'or' ? 'or' : 'and';
              edit(group.id, (node) => (node.kind === 'group' ? { ...node, op } : node));
            }}
          >
            <option value="and">{t('publicGallery.search.matchAll')}</option>
            <option value="or">{t('publicGallery.search.matchAny')}</option>
          </select>
        </label>
        {group.id !== root.id && (
          <button
            type="button"
            className="pg-icon-button"
            aria-label={t('publicGallery.search.removeGroup')}
            title={t('publicGallery.search.removeGroup')}
            onClick={() => {
              edit(group.id, () => null);
            }}
          >
            <Icon icon={X} />
          </button>
        )}
      </div>
      {group.children.length === 0 && <p className="pg-muted">{t('publicGallery.search.empty')}</p>}
      <ul className="pg-group-list">
        {group.children.map((child) =>
          child.kind === 'condition' ? (
            <ConditionRow
              key={child.id}
              condition={child}
              catalog={catalog}
              products={products}
              choices={choices}
              invalid={invalid.has(child.id)}
              onChange={(next) => {
                edit(child.id, () => next);
              }}
              onRemove={() => {
                edit(child.id, () => null);
              }}
            />
          ) : (
            <li key={child.id} className="pg-subgroup">
              <GroupView root={root} group={child} catalog={catalog} products={products} choices={choices} limits={limits} invalid={invalid} onChange={onChange} />
            </li>
          ),
        )}
      </ul>
      <div className="pg-group-actions">
        <Button
          size="small"
          disabled={!canAddCondition || firstField === undefined}
          onClick={() => {
            if (firstField === undefined) return;
            const added = newCondition(firstField.field, firstField.operators[0] ?? 'eq');
            edit(group.id, (node) => (node.kind === 'group' ? { ...node, children: [...node.children, added] } : node));
          }}
        >
          <Icon icon={Plus} />
          {t('publicGallery.search.addCondition')}
        </Button>
        <Button
          size="small"
          disabled={!canAddGroup}
          onClick={() => {
            edit(group.id, (node) => (node.kind === 'group' ? { ...node, children: [...node.children, emptyGroup('or')] } : node));
          }}
        >
          <Icon icon={Plus} />
          {t('publicGallery.search.addGroup')}
        </Button>
      </div>
    </div>
  );
}

interface PublicSearchProps {
  readonly catalog: PublicSearchCatalog;
  readonly products: readonly PublicSelector[];
  readonly applied: AppliedSearch;
  /** A line about the address filter that was ignored, or `null`. */
  readonly notice: string | null;
  readonly onApply: (next: AppliedSearch) => void;
}

/**
 * The search box and the filter builder of the public gallery (task 393): text over the titles, and a builder of
 * conditions in `and`/`or` groups. Nothing runs until the visitor applies it; a condition that is not complete is
 * marked and stops the apply, so the server is never asked something it would refuse.
 */
export function PublicSearch({ catalog, products, applied, notice, onApply }: PublicSearchProps) {
  const { t } = useI18n();
  const choices = useChoices(catalog, products);
  const limits = useMemo(() => builderLimits(catalog.limits), [catalog]);
  const [text, setText] = useState(applied.text);
  const [tree, setTree] = useState<GroupDraft>(applied.tree);
  const [open, setOpen] = useState(countConditions(applied.tree) > 0);
  const [invalid, setInvalid] = useState<ReadonlySet<number>>(new Set());
  const [shortText, setShortText] = useState(false);
  const panel = useId();
  const count = countConditions(applied.tree);
  const min = catalog.limits.minContainsChars;

  const apply = () => {
    const bad = invalidConditions(tree, choices, limits);
    const trimmed = text.trim();
    const tooShort = trimmed !== '' && charCount(trimmed) < min;
    setInvalid(new Set(bad));
    setShortText(tooShort);
    if (bad.length > 0 || tooShort) return;
    onApply({ text: trimmed, tree });
  };
  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    apply();
  };
  const clear = () => {
    const fresh = emptyGroup();
    setText('');
    setTree(fresh);
    setInvalid(new Set());
    setShortText(false);
    onApply({ text: '', tree: fresh });
  };
  const searching = isSearching(applied) || text !== '' || countConditions(tree) > 0;
  const line = useSearchSummary(applied, catalog, products);
  return (
    <section className="pg-search" aria-label={t('publicGallery.search.title')}>
      <form className="pg-search-bar" role="search" onSubmit={submit}>
        <input
          type="search"
          className="pg-input pg-search-input"
          aria-label={t('publicGallery.search.label')}
          placeholder={t('publicGallery.search.placeholder')}
          aria-invalid={shortText}
          maxLength={catalog.limits.maxValueBytes}
          value={text}
          onChange={(event) => {
            setText(event.target.value);
            setShortText(false);
          }}
        />
        <Button type="submit" variant="primary">
          <Icon icon={Search} />
          {t('publicGallery.search.submit')}
        </Button>
        <Button
          aria-expanded={open}
          aria-controls={panel}
          onClick={() => {
            setOpen((value) => !value);
          }}
        >
          <Icon icon={Filter} />
          {count > 0 ? t('publicGallery.search.filtersCount', { count }) : t('publicGallery.search.filters')}
        </Button>
        {searching && (
          <Button variant="ghost" onClick={clear}>
            {t('publicGallery.search.clear')}
          </Button>
        )}
      </form>
      {shortText && (
        <p className="pg-error" role="alert">
          {t('publicGallery.search.textTooShort', { count: min })}
        </p>
      )}
      {notice !== null && (
        <p className="pg-notice" role="status">
          {notice}
        </p>
      )}
      <div id={panel} hidden={!open} className="pg-builder">
        {open && (
          <>
            <h3 className="pg-builder-title">{t('publicGallery.search.builderTitle')}</h3>
            <GroupView root={tree} group={tree} catalog={catalog} products={products} choices={choices} limits={limits} invalid={invalid} onChange={setTree} />
            {invalid.size > 0 && (
              <p className="pg-error" role="alert">
                {t('publicGallery.search.invalid')}
              </p>
            )}
            <div className="pg-group-actions">
              <Button variant="primary" onClick={apply}>
                {t('publicGallery.search.apply')}
              </Button>
            </div>
          </>
        )}
      </div>
      {line !== null && (
        <p className="pg-search-summary" aria-live="polite">
          {t('publicGallery.search.showing', { filter: line })}
        </p>
      )}
    </section>
  );
}
