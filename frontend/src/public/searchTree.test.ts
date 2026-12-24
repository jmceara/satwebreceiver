// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { PublicSearchCatalog, PublicSearchNode } from '../api/publicGallery';
import {
  builderLimits,
  composeFilter,
  conditionValue,
  decodeFilter,
  depthOf,
  emptyGroup,
  encodeFilter,
  invalidConditions,
  newCondition,
  splitList,
  summary,
  toApi,
  updateNode,
  type Choices,
  type ConditionDraft,
  type GroupDraft,
  type SummaryWords,
} from './searchTree';

const CATALOG: PublicSearchCatalog = {
  fields: [
    { field: 'kind', operators: ['eq', 'in'], values: ['image', 'animation'] },
    { field: 'product', operators: ['eq', 'in'] },
    { field: 'channel', operators: ['eq', 'in'] },
    { field: 'region', operators: ['eq', 'in'] },
    { field: 'time', operators: ['between'] },
    { field: 'title', operators: ['contains'] },
  ],
  limits: {
    maxDepth: 3,
    maxConditions: 12,
    maxInValues: 20,
    maxPageSize: 60,
    defaultPageSize: 24,
    maxResults: 1000,
    minContainsChars: 2,
    maxValueBytes: 128,
    maxBodyBytes: 8192,
  },
};
const LIMITS = builderLimits(CATALOG.limits);
const choices: Choices = (field) => (field === 'kind' ? ['image', 'animation'] : field === 'product' ? ['channel:13', 'rule:fc'] : undefined);

const WORDS: SummaryWords = {
  field: (f) => (f[0] ?? '').toUpperCase() + f.slice(1),
  operator: (_f, o) => ({ eq: 'is', in: 'is one of', contains: 'contains', between: 'is between' })[o] ?? o,
  value: (_f, v) => v,
  and: 'and',
  or: 'or',
  day: (d) => d,
};

function condition(field: string, operator: string, change: Partial<ConditionDraft> = {}): ConditionDraft {
  return { ...newCondition(field, operator), ...change };
}

function group(op: 'and' | 'or', ...children: GroupDraft['children'][number][]): GroupDraft {
  return { ...emptyGroup(op), children };
}

describe('the filter of the public gallery', () => {
  it('leaves room for the conditions the page adds itself', () => {
    expect(LIMITS).toMatchObject({ maxDepth: 2, maxConditions: 8, maxInValues: 20, minContainsChars: 2 });
  });

  it('checks a condition by the type of its field', () => {
    const value = (c: ConditionDraft) => conditionValue(c, choices, LIMITS);
    expect(value(condition('channel', 'eq', { text: ' 13 ' }))).toBe('13');
    expect(value(condition('channel', 'eq', { text: '' }))).toBeNull();
    expect(value(condition('channel', 'eq', { text: 'x'.repeat(129) }))).toBeNull();
    expect(value(condition('channel', 'in', { text: '13, 14,13' }))).toEqual(['13', '14']);
    expect(value(condition('channel', 'in', { text: Array.from({ length: 21 }, (_, i) => `c${String(i)}`).join(',') }))).toBeNull();
    expect(value(condition('kind', 'eq', { picks: ['animation'] }))).toBe('animation');
    expect(value(condition('kind', 'eq', { picks: ['video'] }))).toBeNull();
    expect(value(condition('kind', 'in', { picks: ['image', 'animation'] }))).toEqual(['image', 'animation']);
    expect(value(condition('kind', 'in', { picks: [] }))).toBeNull();
    expect(value(condition('title', 'contains', { text: 'a' }))).toBeNull();
    expect(value(condition('title', 'contains', { text: 'é€' }))).toBe('é€');
    expect(value(condition('time', 'between', { from: '2026-12-01', to: '2026-12-02' }))).toEqual(['2026-12-01T00:00:00Z', '2026-12-03T00:00:00Z']);
    expect(value(condition('time', 'between', { from: '2026-12-01' }))).toEqual(['2026-12-01T00:00:00Z', null]);
    expect(value(condition('time', 'between', { from: '2026-12-05', to: '2026-12-01' }))).toBeNull();
    expect(value(condition('time', 'between', {}))).toBeNull();
    expect(value(condition('time', 'between', { from: 'yesterday' }))).toBeNull();
    expect(splitList(' a ,, b ,a')).toEqual(['a', 'b']);
  });

  it('names the conditions that are not complete and leaves empty groups out of the request', () => {
    const bad = condition('title', 'contains', { text: 'a' });
    const good = condition('channel', 'eq', { text: '13' });
    const tree = group('and', good, bad, group('or'));
    expect(invalidConditions(tree, choices, LIMITS)).toEqual([bad.id]);
    const api = toApi(group('and', good, group('or'), group('or', condition('region', 'eq', { text: 'Full Disk' }))), choices, LIMITS);
    expect(api).toEqual({
      op: 'and',
      children: [
        { field: 'channel', operator: 'eq', value: '13' },
        { op: 'or', children: [{ field: 'region', operator: 'eq', value: 'Full Disk' }] },
      ],
    });
    expect(toApi(emptyGroup(), choices, LIMITS)).toBeNull();
  });

  it('edits a tree without changing the original', () => {
    const inner = condition('channel', 'eq');
    const root = group('and', group('or', inner));
    const next = updateNode(root, inner.id, () => null);
    expect(depthOf(root)).toBe(2);
    expect(JSON.stringify(root)).toContain('channel');
    expect(JSON.stringify(next)).not.toContain('channel');
  });

  it('ands the conditions of the page with the visitor tree, keeping the depth', () => {
    const extra: PublicSearchNode = { field: 'region', operator: 'eq', value: 'Full Disk' };
    expect(composeFilter(null, [])).toBeUndefined();
    expect(composeFilter(null, [extra])).toEqual(extra);
    const anded: PublicSearchNode = { op: 'and', children: [{ field: 'channel', operator: 'eq', value: '13' }] };
    expect(composeFilter(anded, [extra])).toEqual({ op: 'and', children: [extra, { field: 'channel', operator: 'eq', value: '13' }] });
    const ored: PublicSearchNode = { op: 'or', children: [{ field: 'channel', operator: 'eq', value: '13' }, { field: 'channel', operator: 'eq', value: '14' }] };
    expect(composeFilter(ored, [extra])).toEqual({ op: 'and', children: [extra, ored] });
  });

  it('writes a readable line with the groups in parentheses', () => {
    const tree: PublicSearchNode = {
      op: 'and',
      children: [
        { field: 'channel', operator: 'eq', value: '13' },
        {
          op: 'or',
          children: [
            { field: 'region', operator: 'eq', value: 'Full disk' },
            { field: 'region', operator: 'eq', value: 'Americas' },
          ],
        },
      ],
    };
    expect(summary(tree, WORDS)).toBe('Channel is 13 and (Region is Full disk or Region is Americas)');
    expect(summary({ field: 'kind', operator: 'in', value: ['image', 'animation'] }, WORDS)).toBe('Kind is one of image, animation');
    expect(summary({ field: 'time', operator: 'between', value: ['2026-12-01T00:00:00Z', '2026-12-03T00:00:00Z'] }, WORDS)).toBe(
      'Time is between 2026-12-01 – 2026-12-02',
    );
  });

  it('round-trips through the address and refuses anything the page would not write', () => {
    const tree = group('or', condition('channel', 'in', { text: '13, 14' }), group('and', condition('kind', 'eq', { picks: ['animation'] }), condition('time', 'between', { from: '2026-12-01', to: '2026-12-02' })), condition('title', 'contains', { text: 'météo' }));
    const api = toApi(tree, choices, LIMITS);
    if (api === null) throw new Error('the tree is valid');
    const text = encodeFilter(api);
    expect(text).toMatch(/^[A-Za-z0-9_-]+$/);
    const back = decodeFilter(text, CATALOG, choices, LIMITS);
    expect(back).not.toBeNull();
    expect(back === null ? null : toApi(back, choices, LIMITS)).toEqual(api);

    const encode = (value: unknown) => encodeFilter(value as PublicSearchNode);
    const refuse = (text: string) => decodeFilter(text, CATALOG, choices, LIMITS);
    expect(refuse('')).toBeNull();
    expect(refuse('not base64 !')).toBeNull();
    expect(refuse('e30')).toBeNull();
    expect(refuse('A'.repeat(2_001))).toBeNull();
    expect(refuse(encode({ field: 'path', operator: 'eq', value: 'x' }))).toBeNull();
    expect(refuse(encode({ field: 'channel', operator: 'contains', value: 'xx' }))).toBeNull();
    expect(refuse(encode({ field: 'title', operator: 'contains', value: 'a' }))).toBeNull();
    expect(refuse(encode({ field: 'kind', operator: 'eq', value: 'video' }))).toBeNull();
    expect(refuse(encode({ field: 'channel', operator: 'eq', value: '1', extra: true }))).toBeNull();
    expect(refuse(encode({ op: 'xor', children: [] }))).toBeNull();
    expect(refuse(encode({ field: 'time', operator: 'between', value: ['2026-12-01T10:00:00Z', null] }))).toBeNull();
    // Past the depth and the conditions the page lets a visitor build.
    const deep = { op: 'and', children: [{ op: 'or', children: [{ op: 'and', children: [{ field: 'channel', operator: 'eq', value: '1' }] }] }] };
    expect(refuse(encode(deep))).toBeNull();
    const many = { op: 'or', children: Array.from({ length: 9 }, (_, i) => ({ field: 'channel', operator: 'eq', value: String(i) })) };
    expect(refuse(encode(many))).toBeNull();
    // A bare condition is accepted as a group of one.
    expect(refuse(encode({ field: 'channel', operator: 'eq', value: '13' }))?.children).toHaveLength(1);
  });
});
