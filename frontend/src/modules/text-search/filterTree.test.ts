// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import {
  DEFAULT_PAGE_SIZE,
  effectiveColumns,
  emptyGroup,
  filterReducer,
  fromWire,
  inputDateTime,
  moveColumn,
  newCondition,
  nextSort,
  nodeAtPath,
  parseSort,
  parseView,
  sameFilter,
  summarize,
  toWire,
  viewParams,
  wireDateTime,
  type DraftCondition,
  type DraftGroup,
  type SummaryWords,
} from './filterTree';
import { BULLETINS } from './textSearchFixtures';

function field(key: string) {
  const found = BULLETINS.fields.find((f) => f.key === key);
  if (found === undefined) throw new Error(`no field ${key}`);
  return found;
}

function condition(key: string, changes: Partial<DraftCondition> = {}): DraftCondition {
  return { ...newCondition(field(key)), ...changes };
}

function group(children: DraftGroup['children'], op: 'and' | 'or' = 'and', not = false): DraftGroup {
  return { ...emptyGroup(op), not, children };
}

describe('the filter reducer', () => {
  it('adds a condition and a subgroup, and nests them', () => {
    let root = emptyGroup();
    root = filterReducer(root, { type: 'addCondition', group: root.id, condition: condition('station') });
    const sub = emptyGroup('or');
    root = filterReducer(root, { type: 'addGroup', group: root.id, child: sub });
    root = filterReducer(root, { type: 'addCondition', group: sub.id, condition: condition('class') });
    expect(root.children).toHaveLength(2);
    const inner = root.children[1];
    expect(inner?.kind === 'group' && inner.children).toHaveLength(1);
  });

  it('switches the combination of a group and negates it', () => {
    let root = emptyGroup();
    root = filterReducer(root, { type: 'setOp', group: root.id, op: 'or' });
    root = filterReducer(root, { type: 'setNot', group: root.id, not: true });
    expect([root.op, root.not]).toEqual(['or', true]);
  });

  it('removes the last condition of a subgroup together with the subgroup, and only empties the root', () => {
    const only = condition('station');
    const sub = group([only], 'or');
    const keep = condition('class');
    let root = group([keep, sub]);
    root = filterReducer(root, { type: 'remove', id: only.id });
    expect(root.children).toEqual([keep]);
    root = filterReducer(root, { type: 'remove', id: keep.id });
    expect(root.children).toEqual([]);
    expect(root.kind).toBe('group');
  });

  it('keeps an already empty subgroup that the person added and has not filled', () => {
    const sub = emptyGroup('or');
    const root = group([sub]);
    expect(filterReducer(root, { type: 'remove', id: 'nothing' }).children).toHaveLength(1);
  });

  it('resets the operator and the value when the field changes to another type', () => {
    const c = condition('received_at', { operator: 'between', value: '2026-12-01T00:00', value2: '2026-12-02T00:00' });
    const root = group([c]);
    const next = filterReducer(root, { type: 'setField', id: c.id, field: field('size'), previous: field('received_at') });
    const changed = next.children[0] as DraftCondition;
    expect(changed.field).toBe('size');
    expect(changed.operator).toBe('equals');
    expect([changed.value, changed.value2, changed.list]).toEqual(['', '', []]);
    expect(changed.id).toBe(c.id);
  });

  it('keeps the operator and the value when the new field has the same type', () => {
    const c = condition('station', { operator: 'contains', value: 'KW' });
    const next = filterReducer(group([c]), { type: 'setField', id: c.id, field: field('office'), previous: field('station') });
    const changed = next.children[0] as DraftCondition;
    expect([changed.field, changed.operator, changed.value]).toEqual(['office', 'contains', 'KW']);
  });

  it('keeps no value for an operator that takes none, and drops the old one for another class', () => {
    const c = condition('station', { operator: 'equals', value: 'KWBC' });
    let root = filterReducer(group([c]), { type: 'setOperator', id: c.id, operator: 'is_empty', field: field('station') });
    expect((root.children[0] as DraftCondition).value).toBe('');
    root = filterReducer(root, { type: 'setOperator', id: c.id, operator: 'in', field: field('station') });
    root = filterReducer(root, { type: 'setList', id: c.id, list: ['A', 'B'] });
    root = filterReducer(root, { type: 'setOperator', id: c.id, operator: 'contains', field: field('station') });
    expect((root.children[0] as DraftCondition).list).toEqual([]);
  });

  it('starts an enumeration on its first value and a boolean on yes', () => {
    expect(condition('tier').value).toBe('A');
    expect(condition('truncated').value).toBe('true');
  });

  it('clears everything but keeps the combination of the root', () => {
    const root = group([condition('station')], 'or');
    const cleared = filterReducer(root, { type: 'clear' });
    expect([cleared.children, cleared.op]).toEqual([[], 'or']);
  });
});

describe('the request mapping', () => {
  it('sends nothing for a tree with no condition', () => {
    expect(toWire(group([emptyGroup()]), BULLETINS)).toEqual({ wire: undefined, issues: [] });
  });

  it('types the values by the field and keeps the structure, groups and negation', () => {
    const root = group([
      condition('station', { operator: 'equals', value: 'KWBC' }),
      group(
        [
          condition('size', { operator: 'greater', value: '100' }),
          condition('truncated', { operator: 'equals', value: 'false' }),
          condition('tier', { operator: 'in', list: ['A', 'B'] }),
        ],
        'or',
        true,
      ),
    ]);
    const { wire, issues } = toWire(root, BULLETINS);
    expect(issues).toEqual([]);
    expect(wire).toEqual({
      op: 'and',
      children: [
        { field: 'station', operator: 'equals', value: 'KWBC' },
        {
          op: 'or',
          not: true,
          children: [
            { field: 'size', operator: 'greater', value: 100 },
            { field: 'truncated', operator: 'equals', value: false },
            { field: 'tier', operator: 'in', values: ['A', 'B'] },
          ],
        },
      ],
    });
  });

  it('orders a range and writes a date-time as UTC', () => {
    const root = group([condition('received_at', { operator: 'between', value: '2026-12-02T10:30', value2: '2026-12-01T08:00:15' })]);
    expect(toWire(root, BULLETINS).wire).toEqual({
      op: 'and',
      children: [
        {
          field: 'received_at',
          operator: 'between',
          values: ['2026-12-01T08:00:15Z', '2026-12-02T10:30:00Z'],
        },
      ],
    });
  });

  it('sends no value for is empty', () => {
    const root = group([condition('station', { operator: 'is_empty', value: 'left over' })]);
    expect(toWire(root, BULLETINS).wire).toEqual({ op: 'and', children: [{ field: 'station', operator: 'is_empty' }] });
  });

  it('names the conditions with a missing or wrong value, and sends nothing wrong silently', () => {
    const missing = condition('station', { value: '' });
    const notInteger = condition('size', { value: '1.5' });
    const noDate = condition('received_at', { value: 'yesterday' });
    const emptyList = condition('station', { operator: 'in', list: ['', ' '] });
    const { issues } = toWire(group([missing, notInteger, noDate, emptyList]), BULLETINS);
    expect(issues).toEqual([
      { id: missing.id, code: 'required' },
      { id: notInteger.id, code: 'integer' },
      { id: noDate.id, code: 'datetime' },
      { id: emptyList.id, code: 'required' },
    ]);
  });

  it('finds the condition that a path of the server points at', () => {
    const a = condition('station');
    const b = condition('class');
    const sub = group([b], 'or');
    const root = group([a, sub]);
    expect(nodeAtPath(root, 'filter.children[0].value')).toBe(a.id);
    expect(nodeAtPath(root, 'filter.children[1].children[0].operator')).toBe(b.id);
    expect(nodeAtPath(root, 'filter.children[1]')).toBe(sub.id);
    expect(nodeAtPath(root, 'filter.children[7]')).toBeNull();
    expect(nodeAtPath(root, 'columns[0]')).toBeNull();
  });

  it('reads a date-time as UTC and rejects what is not one', () => {
    expect(wireDateTime('2026-12-01T08:00')).toBe('2026-12-01T08:00:00Z');
    expect(wireDateTime('2026-13-01T08:00')).toBeNull();
    expect(wireDateTime('01/12/2026')).toBeNull();
    expect(inputDateTime('2026-12-01T08:00:00Z')).toBe('2026-12-01T08:00');
    expect(inputDateTime('2026-12-01T08:00:09Z')).toBe('2026-12-01T08:00:09');
  });
});

describe('the address round trip', () => {
  const root = group([
    condition('station', { operator: 'contains', value: 'KW' }),
    group([condition('size', { operator: 'between', value: '10', value2: '20' }), condition('tier', { operator: 'in', list: ['A', 'C'] })], 'or'),
    condition('received_at', { operator: 'greater_or_equal', value: '2026-12-01T00:00' }),
  ]);

  it('rebuilds the same tree from the wire form', () => {
    const { wire } = toWire(root, BULLETINS);
    const back = fromWire(wire, BULLETINS);
    expect(sameFilter(back, root)).toBe(true);
    const second = toWire(back, BULLETINS).wire;
    expect(second).toEqual(wire);
  });

  it('writes the view into the address and reads it back', () => {
    const { wire } = toWire(root, BULLETINS);
    const view = {
      source: 'bulletins',
      filter: wire ?? null,
      columns: ['received_at', 'station', 'text'],
      sort: [
        { field: 'received_at', direction: 'desc' as const },
        { field: 'size', direction: 'asc' as const },
      ],
      size: 100,
      page: 3,
      saved: 7,
    };
    const params = viewParams(view);
    expect(parseView(new URLSearchParams(params.toString()))).toEqual(view);
  });

  it('writes only what differs from the default', () => {
    expect(viewParams({ source: null, filter: null, columns: null, sort: [], size: DEFAULT_PAGE_SIZE, page: 1, saved: null }).toString()).toBe('');
  });

  it('leaves out what is not valid instead of failing', () => {
    const view = parseView(
      new URLSearchParams('source=Bad Source&f={broken&cols=ok,not ok,x;y&sort=a:up,b:desc,a:asc&size=7&page=-2&saved=abc'),
    );
    expect(view).toEqual({ source: null, filter: null, columns: ['ok'], sort: [{ field: 'b', direction: 'desc' }, { field: 'a', direction: 'asc' }], size: DEFAULT_PAGE_SIZE, page: 1, saved: null });
  });

  it('leaves out a condition the catalogue does not know', () => {
    const tree = fromWire({ op: 'and', children: [{ field: 'nope', operator: 'equals', value: 'x' }, { field: 'station', operator: 'bogus', value: 'x' }, { field: 'station', operator: 'equals', value: 'KWBC' }] }, BULLETINS);
    expect(tree.children).toHaveLength(1);
  });

  it('wraps a single condition in a root group', () => {
    const tree = fromWire({ field: 'station', operator: 'equals', value: 'KWBC' }, BULLETINS);
    expect(tree.children).toHaveLength(1);
  });

  it('keeps at most three sort keys', () => {
    expect(parseSort('a:asc,b:asc,c:asc,d:asc')).toHaveLength(3);
  });
});

describe('sorting and columns', () => {
  it('goes ascending, descending, none on a click', () => {
    let sort = nextSort([], 'size', false, 3);
    expect(sort).toEqual([{ field: 'size', direction: 'asc' }]);
    sort = nextSort(sort, 'size', false, 3);
    expect(sort).toEqual([{ field: 'size', direction: 'desc' }]);
    expect(nextSort(sort, 'size', false, 3)).toEqual([]);
  });

  it('replaces the sort on a plain click and adds a key with Shift, up to the limit', () => {
    const one = nextSort([{ field: 'size', direction: 'asc' }], 'station', false, 3);
    expect(one).toEqual([{ field: 'station', direction: 'asc' }]);
    let many = nextSort([{ field: 'size', direction: 'asc' }], 'station', true, 2);
    expect(many.map((k) => k.field)).toEqual(['size', 'station']);
    many = nextSort(many, 'office', true, 2);
    expect(many.map((k) => k.field)).toEqual(['size', 'station']);
    many = nextSort(many, 'size', true, 2);
    expect(many[0]).toEqual({ field: 'size', direction: 'desc' });
  });

  it('chooses the columns: the address, then the remembered, then the default, only known fields', () => {
    expect(effectiveColumns(BULLETINS, ['station', 'nope'], ['size'])).toEqual(['station']);
    expect(effectiveColumns(BULLETINS, null, ['size', 'text'])).toEqual(['size', 'text']);
    expect(effectiveColumns(BULLETINS, ['nope'], null)).toEqual(BULLETINS.defaultColumns);
  });

  it('moves a column and stops at the ends', () => {
    expect(moveColumn(['a', 'b', 'c'], 'b', -1)).toEqual(['b', 'a', 'c']);
    expect(moveColumn(['a', 'b', 'c'], 'c', 1)).toEqual(['a', 'b', 'c']);
    expect(moveColumn(['a', 'b', 'c'], 'a', -1)).toEqual(['a', 'b', 'c']);
  });
});

describe('the summary in words', () => {
  const words: SummaryWords = {
    field: (key) => key,
    operator: (op) => op,
    and: 'and',
    or: 'or',
    not: 'not',
    nothing: 'every record',
  };

  it('says a record of no condition', () => {
    expect(summarize(emptyGroup(), words)).toBe('every record');
  });

  it('writes the groups, the combinations and the negation', () => {
    const root = group([
      condition('station', { operator: 'equals', value: 'KWBC' }),
      group([condition('size', { operator: 'between', value: '1', value2: '5' }), condition('tier', { operator: 'is_empty' })], 'or', true),
    ]);
    expect(summarize(root, words)).toBe('station equals “KWBC” and not (size between “1” – “5” or tier is_empty)');
  });
});
