// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { OperationInfo } from '../../api/enhancement';
import type { FieldProblem } from '../../api/types';
import { SOURCE_IDS, catalog, recipe, resolution, siblings } from '../../test/compositionFixtures';
import {
  EMPTY_DRAFT,
  FINISH_OPERATIONS,
  ROLE_OPERATIONS,
  allowedOperations,
  channelsOf,
  draftFromRecipe,
  isInfrared,
  offsetSeconds,
  reasonCode,
  recipeIdFromName,
  recipeBody,
  resolvedRole,
  roleHasProblems,
  scanRecipe,
  siblingOfChannel,
  sortCompositionProblems,
  sourcesOf,
  stepCount,
  type Draft,
} from './composition';

const op = (id: string, channels: OperationInfo['channels'] = 'gray', parameters: OperationInfo['parameters'] = []): OperationInfo => ({
  id,
  version: 1,
  bitDepth: 'preserved',
  channels,
  parameters,
});
const GAMMA = op('gamma', 'gray', [{ name: 'gamma', type: 'integer', min: 10, max: 1000, default: 100, scale: 100, unit: '' }]);
const OPERATIONS = [op('invert'), op('crop'), op('rotate'), op('flip'), op('levels'), GAMMA, op('lut'), op('colormap', 'grayToColor'), op('gradient', 'grayToColor')];

const problem = (field: string, code = 'parameter', message = 'm'): FieldProblem => ({ field, code, message });

describe('the operations of a stage', () => {
  it('are the pointwise ones for a role and add the geometry for the final steps, in the order the server lists them', () => {
    expect(allowedOperations(OPERATIONS, ROLE_OPERATIONS).map((o) => o.id)).toEqual(['invert', 'levels', 'gamma', 'lut']);
    expect(allowedOperations(OPERATIONS, FINISH_OPERATIONS).map((o) => o.id)).toEqual(['invert', 'crop', 'rotate', 'flip', 'levels', 'gamma', 'lut']);
  });

  it('never offer a colour operation, and leave out one the server does not know', () => {
    const offered = allowedOperations([...OPERATIONS.slice(0, 2)], FINISH_OPERATIONS).map((o) => o.id);
    expect(offered).toEqual(['invert', 'crop']);
    expect(allowedOperations(OPERATIONS, FINISH_OPERATIONS).some((o) => o.channels === 'grayToColor')).toBe(false);
  });
});

describe('the body of a recipe', () => {
  it('writes every parameter of every step, and leaves out an empty chain, an empty finish and a blank description', () => {
    const loaded = draftFromRecipe(recipe(), { kind: 'custom' }, OPERATIONS, 1);
    expect(loaded.skipped).toBe(0);
    const body = recipeBody({ ...loaded.draft, description: '   ' }, OPERATIONS);
    expect(body).toEqual({
      schema: 1,
      name: 'Infrared 7 / 13 / 15, plain',
      roles: {
        red: { channel: '7', chain: [{ id: 'invert', version: 1, parameters: {} }] },
        green: { channel: '13' },
        blue: { channel: '15' },
      },
      finish: [{ id: 'gamma', version: 1, parameters: { gamma: 120 } }],
    });
    expect('description' in body).toBe(false);
    const bare = recipeBody({ ...loaded.draft, roles: { ...loaded.draft.roles, red: { channel: '7', steps: [] } }, finish: [] }, OPERATIONS);
    expect('finish' in bare).toBe(false);
    expect(bare.roles.red).toEqual({ channel: '7' });
  });

  it('trims the name and the description, and names an unnamed recipe with the fallback the screen gives', () => {
    const named = recipeBody({ ...EMPTY_DRAFT, name: '  Mine  ', description: ' about it ' }, OPERATIONS);
    expect(named.name).toBe('Mine');
    expect(named.description).toBe('about it');
    expect(recipeBody(EMPTY_DRAFT, OPERATIONS, 'Fallback').name).toBe('Fallback');
  });

  it('keeps the parameters the operator set and skips a step whose operation the server does not know', () => {
    const unknown = recipe({ finish: [{ id: 'gamma', parameters: { gamma: 250 } }, { id: 'sharpen', parameters: {} }] });
    const loaded = draftFromRecipe(unknown, { kind: 'saved', id: 'x' }, OPERATIONS, 10);
    expect(loaded.skipped).toBe(1);
    expect(loaded.draft.origin).toEqual({ kind: 'saved', id: 'x' });
    expect(recipeBody(loaded.draft, OPERATIONS).finish).toEqual([{ id: 'gamma', version: 1, parameters: { gamma: 250 } }]);
  });

  it('gives every step of a loaded recipe its own key, from the first key it was given, and says how many it used', () => {
    const loaded = draftFromRecipe(recipe(), { kind: 'custom' }, OPERATIONS, 40);
    const keys = [...loaded.draft.roles.red.steps, ...loaded.draft.roles.green.steps, ...loaded.draft.roles.blue.steps, ...loaded.draft.finish].map((s) => s.key);
    expect(keys).toEqual([40, 41]);
    expect(loaded.used).toBe(2);
    expect(stepCount(recipe())).toBe(2);
    expect(stepCount(recipe({ finish: undefined, roles: { red: { channel: '1' }, green: { channel: '2' }, blue: { channel: '3' } } }))).toBe(0);
  });

  it('asks the scan for the channels alone, so a step does not change which files are looked for', () => {
    expect(scanRecipe({ red: '7', green: '13', blue: '15' })).toEqual({
      schema: 1,
      name: 'scan',
      roles: { red: { channel: '7' }, green: { channel: '13' }, blue: { channel: '15' } },
    });
  });
});

describe('the channels and the sources', () => {
  it('are known only when every role has a channel', () => {
    expect(channelsOf(EMPTY_DRAFT)).toBeNull();
    const draft: Draft = { ...EMPTY_DRAFT, roles: { red: { channel: '7', steps: [] }, green: { channel: '', steps: [] }, blue: { channel: '15', steps: [] } } };
    expect(channelsOf(draft)).toBeNull();
    expect(channelsOf({ ...draft, roles: { ...draft.roles, green: { channel: '13', steps: [] } } })).toEqual({ red: '7', green: '13', blue: '15' });
  });

  it('give a file to every role only when the scan does, and never guess for a role that has none', () => {
    const complete = resolution(recipe());
    expect(sourcesOf(complete)).toEqual({ red: SOURCE_IDS['7'], green: SOURCE_IDS['13'], blue: SOURCE_IDS['15'] });
    const lacking = resolution(recipe({ roles: { ...recipe().roles, blue: { channel: '99' } } }));
    expect(lacking.complete).toBe(false);
    expect(sourcesOf(lacking)).toBeNull();
    expect(sourcesOf(null)).toBeNull();
    expect(resolvedRole(lacking, 'blue')?.status).toBe('missing');
    expect(resolvedRole(null, 'red')).toBeNull();
  });

  it('find the sibling of a channel', () => {
    expect(siblingOfChannel(siblings().items, '9')?.usable).toBe(false);
    expect(siblingOfChannel(siblings().items, '99')).toBeNull();
  });

  it('read the infrared bands 7 to 16 as inverted counts and nothing else', () => {
    expect(['2', '7', '13', '16', '17', 'C13', ''].map(isInfrared)).toEqual([false, true, true, true, false, false, false]);
  });

  it('show an offset in whole seconds toward zero', () => {
    expect([2_000, -1_500, 999, 0, -999].map(offsetSeconds)).toEqual([2, -1, 0, 0, 0]);
  });
});

describe('the identifier of a saved recipe', () => {
  it('is lower case letters, digits and single dashes, without accents', () => {
    expect(recipeIdFromName('My Clouds!')).toBe('my-clouds');
    expect(recipeIdFromName('  Convecção   RGB 7/13/15 ')).toBe('conveccao-rgb-7-13-15');
    expect(recipeIdFromName('A -- B')).toBe('a-b');
  });

  it('is empty when the name has no letter or digit, and is cut at the longest the server reads', () => {
    expect(recipeIdFromName('???')).toBe('');
    expect(recipeIdFromName('')).toBe('');
    const cut = recipeIdFromName(`${'a'.repeat(47)} bbb`, 48);
    expect(cut.length).toBeLessThanOrEqual(48);
    expect(cut.endsWith('-')).toBe(false);
    expect(recipeIdFromName('x'.repeat(100), catalog().limits.maxIdChars)).toHaveLength(48);
  });
});

describe('the problems the server names', () => {
  it('put a problem of a role chain on its role, as the path the chain editor reads', () => {
    const sorted = sortCompositionProblems('image.invalid_recipe', [
      problem('roles.green.chain[1].parameters.gamma'),
      problem('roles.green.chain[0]', 'unknown_operation'),
      problem('roles.red.chain', 'too_many_steps'),
    ]);
    expect(sorted.roles.green.chain.map((p) => p.field)).toEqual(['chain[1].parameters.gamma', 'chain[0]']);
    expect(sorted.roles.red.chain.map((p) => p.field)).toEqual(['chain']);
    expect(roleHasProblems(sorted, 'green')).toBe(true);
    expect(roleHasProblems(sorted, 'blue')).toBe(false);
    expect(sorted.finish).toEqual([]);
    expect(sorted.general).toEqual([]);
  });

  it('put a problem of the channel on the role, a problem of the final steps on the final steps and the rest on the recipe', () => {
    const sorted = sortCompositionProblems('image.invalid_recipe', [
      problem('roles.blue.channel', 'channel'),
      problem('finish[2].parameters.gamma'),
      problem('finish', 'too_many_steps'),
      problem('name', 'name'),
      problem('$', 'too_large'),
      problem('roles.red', 'shape'),
      problem('roles.red.mystery', 'unknown_member'),
    ]);
    expect(sorted.roles.blue.channel?.code).toBe('channel');
    expect(sorted.finish.map((p) => p.field)).toEqual(['chain[2].parameters.gamma', 'chain']);
    expect(sorted.general.map((p) => p.field)).toEqual(['name', '$']);
    expect(sorted.roles.red.other.map((p) => p.field)).toEqual(['roles.red', 'roles.red.mystery']);
  });

  it('put a mismatch on the role it names, with the code of the reason', () => {
    const sorted = sortCompositionProblems('image.composition_mismatch', [
      problem('sources.blue', 'time_apart', 'The blue source is too far in time.'),
      problem('sources.blue', 'source_incomplete'),
    ]);
    expect(sorted.roles.blue.source?.code).toBe('time_apart');
    expect(roleHasProblems(sorted, 'blue')).toBe(true);
    expect(roleHasProblems(sorted, 'red')).toBe(false);
  });

  it('look at no other error: the fields of a failed request of another kind are not the recipe', () => {
    const sorted = sortCompositionProblems('image.enhancement_failed', [problem('roles.red.channel')]);
    expect(sorted.roles.red.channel).toBeNull();
    expect(sorted.general).toEqual([]);
  });
});

describe('the reasons a file is not a source', () => {
  it('are known by the codes the server sends', () => {
    for (const code of [
      'source_missing',
      'source_duplicate',
      'source_derived',
      'source_incomplete',
      'channel_missing',
      'satellite_unknown',
      'satellite_different',
      'region_unknown',
      'region_different',
      'time_apart',
      'channel_wrong',
      'shape_different',
      'source_changed',
    ]) {
      expect(reasonCode({ code }), code).toBe(code);
    }
  });

  it('read the other spellings of the same reasons as the code they stand for, and leave an unknown one to the sentence of the server', () => {
    expect(reasonCode({ code: 'incomplete' })).toBe('source_incomplete');
    expect(reasonCode({ code: 'wrong_channel' })).toBe('channel_wrong');
    expect(reasonCode({ code: 'missing_source' })).toBe('source_missing');
    expect(reasonCode({ code: 'something_new' })).toBeNull();
  });
});

describe('a two-dimensional lookup recipe (task 105)', () => {
  const lookup = {
    schema: 1 as const,
    name: 'FC',
    roles: { red: { channel: '2' }, green: { channel: '13' }, blue: { channel: '13' } },
    merge: { kind: 'lookup2d' as const, table: 'wxstar', curve: 'wxstar' },
  };

  it('keeps its merge through the editor and has blue repeat green', () => {
    const { draft } = draftFromRecipe(lookup, { kind: 'custom' }, OPERATIONS, 1);
    expect(draft.merge).toEqual(lookup.merge);
    const changed: Draft = { ...draft, roles: { ...draft.roles, green: { channel: '15', steps: [] } } };
    const body = recipeBody(changed, OPERATIONS);
    expect(body.merge).toEqual(lookup.merge);
    expect(body.roles.blue).toEqual({ channel: '15' });
  });

  it('keeps the land and the fusion of a GeoColor recipe through the editor (task 381)', () => {
    const merge = { kind: 'geocolor' as const, table: 'usradioguy', strength: 80, fusion: { gradient: 'ssec-cira-ch13', strength: 75 } };
    const { draft } = draftFromRecipe({ ...lookup, merge }, { kind: 'custom' }, OPERATIONS, 1);
    expect(recipeBody(draft, OPERATIONS).merge).toEqual(merge);
  });

  it('keeps the three channels of a recipe of differences (task 437)', () => {
    const merge = {
      kind: 'difference' as const,
      terms: {
        red: { plus: 'red' as const, minus: 'green' as const, from: -6700, to: 2600 },
        green: { plus: 'green' as const, minus: 'blue' as const, from: -3100, to: 5200 },
        blue: { plus: 'green' as const, from: 243550, to: 292650 },
      },
    };
    const roles = { red: { channel: '15' }, green: { channel: '13' }, blue: { channel: '7' } };
    const { draft } = draftFromRecipe({ ...lookup, roles, merge }, { kind: 'custom' }, OPERATIONS, 1);
    expect(recipeBody(draft, OPERATIONS)).toMatchObject({ roles, merge });
  });

  it('offers the stretch in physical units to a role, never after the merge', () => {
    expect(ROLE_OPERATIONS).toContain('stretch');
    expect(FINISH_OPERATIONS).not.toContain('stretch');
  });
});
