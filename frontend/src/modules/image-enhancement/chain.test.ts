// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { OperationInfo } from '../../api/enhancement';
import { enhancementLink } from './address';
import {
  checkValue,
  chainBody,
  decimalsOf,
  defaultValues,
  fieldTarget,
  fromDisplay,
  isDefault,
  newStep,
  sameChain,
  sortProblems,
  stepProblems,
  stepsFromChain,
  toDisplay,
} from './chain';

const LEVELS: OperationInfo = {
  id: 'levels',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [
    { name: 'blackPoint', type: 'integer', min: 0, max: 10_000, default: 0, scale: 100, unit: '%' },
    { name: 'whitePoint', type: 'integer', min: 0, max: 10_000, default: 10_000, scale: 100, unit: '%' },
  ],
};
const ROTATE: OperationInfo = {
  id: 'rotate',
  version: 1,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [{ name: 'angle', type: 'choice', options: ['90', '180', '270'], default: '90', unit: '°' }],
};
const SHARPEN: OperationInfo = {
  id: 'sharpen',
  version: 3,
  bitDepth: 'preserved',
  channels: 'gray',
  parameters: [{ name: 'strong', type: 'boolean', default: false, unit: '' }],
};
const OPERATIONS = [LEVELS, ROTATE, SHARPEN];

describe('the values of a step', () => {
  it('start from the defaults of the descriptors', () => {
    expect(defaultValues(LEVELS)).toEqual({ blackPoint: 0, whitePoint: 10_000 });
    const step = newStep(7, ROTATE);
    expect(step).toEqual({ key: 7, id: 'rotate', values: { angle: '90' } });
    expect(isDefault(ROTATE, step)).toBe(true);
    expect(isDefault(ROTATE, { ...step, values: { angle: '180' } })).toBe(false);
  });

  it('are checked against the descriptor: type, range and choices', () => {
    const [black] = LEVELS.parameters;
    const [angle] = ROTATE.parameters;
    const [strong] = SHARPEN.parameters;
    if (black === undefined || angle === undefined || strong === undefined) throw new Error('fixture');
    expect(checkValue(black, 2000)).toBeNull();
    expect(checkValue(black, 10_001)).toBe('range');
    expect(checkValue(black, -1)).toBe('range');
    expect(checkValue(black, 1.5)).toBe('type');
    expect(checkValue(black, '5')).toBe('type');
    expect(checkValue(black, undefined)).toBe('type');
    expect(checkValue(angle, '270')).toBeNull();
    expect(checkValue(angle, '45')).toBe('range');
    expect(checkValue(angle, 90)).toBe('range');
    expect(checkValue(strong, true)).toBeNull();
    expect(checkValue(strong, 'yes')).toBe('type');
  });

  it('give the problems of a step by parameter name', () => {
    const step = { key: 1, id: 'levels', values: { blackPoint: 20_000, whitePoint: 5000 } };
    expect(stepProblems(LEVELS, step)).toEqual({ blackPoint: 'range' });
    expect(stepProblems(LEVELS, newStep(2, LEVELS))).toEqual({});
  });
});

describe('the chain of the API', () => {
  it('carries every parameter and the version the server announced, and leaves out what the server does not know', () => {
    const steps = [
      { key: 1, id: 'levels', values: { blackPoint: 1000, whitePoint: 9000 } },
      { key: 2, id: 'nope', values: {} },
      { key: 3, id: 'sharpen', values: { strong: true } },
    ];
    expect(chainBody(steps, OPERATIONS)).toEqual([
      { id: 'levels', version: 1, parameters: { blackPoint: 1000, whitePoint: 9000 } },
      { id: 'sharpen', version: 3, parameters: { strong: true } },
    ]);
  });

  it('is read back into steps with the defaults filled in, counting the steps it cannot load', () => {
    const loaded = stepsFromChain(
      [
        { id: 'levels', version: 1, parameters: { blackPoint: 500 } },
        { id: 'unknown', parameters: {} },
        { id: 'rotate', version: 1, parameters: { angle: '180' } },
      ],
      OPERATIONS,
      10,
    );
    expect(loaded.skipped).toBe(1);
    expect(loaded.steps).toEqual([
      { key: 10, id: 'levels', values: { blackPoint: 500, whitePoint: 10_000 } },
      { key: 11, id: 'rotate', values: { angle: '180' } },
    ]);
    expect(sameChain([{ id: 'a', parameters: {} }], [{ id: 'a', parameters: {} }])).toBe(true);
    expect(sameChain([{ id: 'a', parameters: {} }], [])).toBe(false);
  });
});

describe('a scaled integer', () => {
  it('is shown divided by its scale and read back from what the operator types', () => {
    expect(decimalsOf(100)).toBe(2);
    expect(decimalsOf(1)).toBe(0);
    expect(decimalsOf(10)).toBe(1);
    expect(toDisplay(2000, 100)).toBe(20);
    expect(fromDisplay('20', 100)).toBe(2000);
    expect(fromDisplay('20,5', 100)).toBe(2050);
    expect(fromDisplay(' 0.125 ', 100)).toBe(13);
    expect(fromDisplay('7', 1)).toBe(7);
    expect(fromDisplay('', 100)).toBeNull();
    expect(fromDisplay('abc', 100)).toBeNull();
    expect(fromDisplay('1e3', 100)).toBeNull();
    expect(fromDisplay('1.2.3', 100)).toBeNull();
  });
});

describe('the problems the server names', () => {
  it('are read by step and parameter', () => {
    expect(fieldTarget('chain')).toEqual({ kind: 'chain' });
    expect(fieldTarget('chain[2]')).toEqual({ kind: 'step', step: 2 });
    expect(fieldTarget('chain[1].id')).toEqual({ kind: 'step', step: 1 });
    expect(fieldTarget('chain[0].parameters.blackPoint')).toEqual({ kind: 'parameter', step: 0, parameter: 'blackPoint' });
    expect(fieldTarget('maxSide')).toEqual({ kind: 'other', field: 'maxSide' });
    expect(fieldTarget('chain[x]')).toEqual({ kind: 'other', field: 'chain[x]' });
  });

  it('are sorted: the whole chain, a step, a parameter; the first problem of a place is the one kept', () => {
    const problem = (field: string, message: string) => ({ field, code: 'image.invalid_chain', message });
    const sorted = sortProblems([
      problem('chain', 'whole'),
      problem('chain[1]', 'step'),
      problem('chain[1].parameters.angle', 'first'),
      problem('chain[1].parameters.angle', 'second'),
      problem('maxSide', 'size'),
    ]);
    expect(sorted.general.map((p) => p.message)).toEqual(['whole', 'size']);
    expect(sorted.steps.get(1)?.get('')?.message).toBe('step');
    expect(sorted.steps.get(1)?.get('angle')?.message).toBe('first');
    expect(sorted.steps.get(0)).toBeUndefined();
  });
});

describe('the address', () => {
  it('names the product and keeps the gallery parameters that lead back', () => {
    const id = 'ab'.repeat(16);
    const link = enhancementLink(new URLSearchParams('page=2&size=24&satellite=goes-19&product=other&junk=1'), id);
    expect(link.pathname).toBe('/image-enhancement');
    const search = new URLSearchParams(link.search);
    expect(search.get('product')).toBe(id);
    expect(search.get('page')).toBe('2');
    expect(search.get('size')).toBe('24');
    expect(search.getAll('satellite')).toEqual(['goes-19']);
    expect(search.has('junk')).toBe(false);
  });
});

describe('a text parameter', () => {
  const TABLE: OperationInfo = {
    id: 'gradient',
    version: 1,
    bitDepth: 'eight',
    channels: 'grayToColor',
    parameters: [
      { name: 'preset', type: 'choice', options: ['custom', 'ir-gray'], default: 'ir-gray', unit: '' },
      { name: 'custom', type: 'text', maxLength: 5, unit: '' },
    ],
  };

  it('is empty by default and is checked for its type and length', () => {
    expect(defaultValues(TABLE)).toEqual({ preset: 'ir-gray', custom: '' });
    const step = newStep(1, TABLE);
    expect(isDefault(TABLE, step)).toBe(true);
    expect(isDefault(TABLE, { ...step, values: { ...step.values, custom: 'a' } })).toBe(false);
    const [, text] = TABLE.parameters;
    if (text === undefined) throw new Error('fixture');
    expect(checkValue(text, '')).toBeNull();
    expect(checkValue(text, 'abcde')).toBeNull();
    expect(checkValue(text, 'abcdef')).toBe('range');
    expect(checkValue(text, 5)).toBe('type');
    expect(checkValue(text, undefined)).toBe('type');
    expect(stepProblems(TABLE, { ...step, values: { preset: 'custom', custom: 'abcdef' } })).toEqual({ custom: 'range' });
  });
});
