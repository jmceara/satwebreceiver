// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';

import type { RetentionPolicy, RetentionProductType } from '../../api/retention';
import { createTranslator } from '../../i18n/translate';
import {
  draftOf,
  emptyForm,
  formOf,
  policySentence,
  scheduleOfMinutes,
  sentenceInputOf,
  typeChoices,
  typesOfGroup,
  wholeNumber,
  type PolicyForm,
  type SentenceInput,
} from './retentionModel';

const POLICY: RetentionPolicy = {
  id: 'cap',
  name: 'Cap',
  enabled: false,
  action: 'delete',
  area: 'products',
  satellites: [],
  productTypes: [],
  statuses: [],
  maxTotalMib: 2048,
  digest: 'x',
};

const names: Record<string, string> = { 'goes-19': 'GOES-19', 'goes-18': 'GOES-18' };
const satelliteName = (id: string) => names[id] ?? id;

function sentence(language: 'en' | 'pt-BR', input: Partial<SentenceInput>): string {
  const { t } = createTranslator({ language });
  const base = sentenceInputOf({ ...emptyForm(60), name: 'x' });
  return policySentence(t, language, { ...base, ...input }, satelliteName);
}

describe('the schedule and the size of a policy in the form', () => {
  it('shows an interval in the largest unit that divides it', () => {
    expect(scheduleOfMinutes(60)).toEqual({ every: 1, unit: 'hours' });
    expect(scheduleOfMinutes(10_080)).toEqual({ every: 1, unit: 'weeks' });
    expect(scheduleOfMinutes(1_440)).toEqual({ every: 1, unit: 'days' });
    expect(scheduleOfMinutes(90)).toEqual({ every: 90, unit: 'minutes' });
    expect(scheduleOfMinutes(5)).toEqual({ every: 5, unit: 'minutes' });
  });

  it('starts a policy at the interval of the configuration and shows a size in MiB, GiB or TiB', () => {
    expect(emptyForm(60)).toMatchObject({ every: '1', everyUnit: 'hours', criterion: 'maxAge', limit: '30', unit: 'days' });
    expect(emptyForm(1)).toMatchObject({ every: '5', everyUnit: 'minutes' });
    expect(formOf(POLICY, 60)).toMatchObject({ criterion: 'maxTotalMib', limit: '2', sizeUnit: 'GiB' });
    expect(formOf({ ...POLICY, maxTotalMib: 1536 }, 60)).toMatchObject({ limit: '1536', sizeUnit: 'MiB' });
    expect(formOf({ ...POLICY, maxTotalMib: 2 * 1_048_576 }, 60)).toMatchObject({ limit: '2', sizeUnit: 'TiB' });
    // A policy with a schedule of its own shows it; without one, the interval of the configuration.
    expect(formOf({ ...POLICY, schedule: { every: 2, unit: 'days' } }, 60)).toMatchObject({ every: '2', everyUnit: 'days' });
    expect(formOf(POLICY, 360)).toMatchObject({ every: '6', everyUnit: 'hours' });
  });
});

describe('what the form sends', () => {
  const form = (change: Partial<PolicyForm>): PolicyForm => ({ ...emptyForm(60), id: 'old', name: 'Old', ...change });

  it('converts a size to MiB and keeps the sets, the status and the schedule', () => {
    const result = draftOf(
      form({
        criterion: 'maxTotalMib',
        limit: '10',
        sizeUnit: 'GiB',
        satellites: ['goes-19'],
        productTypes: ['emwin-text', 'unhandled-dcs'],
        statuses: ['incomplete'],
        every: '30',
        everyUnit: 'minutes',
      }),
      true,
    );
    expect(result.problems).toBeNull();
    expect(result.draft).toEqual({
      name: 'Old',
      action: 'delete',
      area: 'products',
      satellites: ['goes-19'],
      productTypes: ['emwin-text', 'unhandled-dcs'],
      statuses: ['incomplete'],
      criterion: 'maxTotalMib',
      limit: 10_240,
      unit: 'days',
      schedule: { every: 30, unit: 'minutes' },
    });
  });

  it('checks the age and the schedule against the bounds of the server, in minutes', () => {
    const problems = (change: Partial<PolicyForm>) => draftOf(form(change), true).problems;
    expect(problems({ limit: '5', unit: 'minutes' })).toBeNull();
    expect(problems({ limit: '4', unit: 'minutes' })).toEqual({ maxAge: 'ageRange' });
    expect(problems({ limit: '36500', unit: 'days' })).toBeNull();
    expect(problems({ limit: '5300', unit: 'weeks' })).toEqual({ maxAge: 'ageRange' });
    expect(problems({ every: '5', everyUnit: 'minutes' })).toBeNull();
    expect(problems({ every: '4', everyUnit: 'minutes' })).toEqual({ schedule: 'scheduleRange' });
    expect(problems({ every: '52', everyUnit: 'weeks' })).toBeNull();
    expect(problems({ every: '53', everyUnit: 'weeks' })).toEqual({ schedule: 'scheduleRange' });
    expect(problems({ every: 'x' })).toEqual({ schedule: 'scheduleRange' });
  });

  it('asks for a whole number and for a valid identifier and name only', () => {
    for (const bad of ['', '0', '1.5', '-3', 'abc', '1e3']) {
      expect(wholeNumber(bad)).toBeNull();
    }
    expect(wholeNumber(' 12 ')).toBe(12);
    expect(draftOf(form({ limit: '0' }), true).problems).toEqual({ maxAge: 'limitInvalid' });
    expect(draftOf(form({ id: 'Bad Id', name: ' ' }), true).problems).toEqual({ id: 'idInvalid', name: 'nameRequired' });
    // The identifier of an existing policy is not checked again: it cannot change.
    expect(draftOf(form({ id: 'Bad Id' }), false).problems).toBeNull();
    expect(draftOf(form({ criterion: 'maxFiles', limit: '2000000000' }), true).problems).toEqual({ maxFiles: 'limitInvalid' });
  });

  it('turns a compaction into the received products by age, with no status', () => {
    const result = draftOf(
      form({ action: 'compactLossless', area: 'all', criterion: 'maxFiles', statuses: ['complete'], limit: '9', unit: 'weeks' }),
      true,
    );
    expect(result.draft).toMatchObject({
      action: 'compactLossless',
      area: 'products',
      criterion: 'maxAge',
      statuses: [],
      limit: 9,
      unit: 'weeks',
    });
  });

  it('turns a reduction into the received products by age, with its parameters', () => {
    const result = draftOf(
      form({ action: 'reduce', area: 'all', criterion: 'maxFiles', statuses: ['complete'], limit: '90', unit: 'days', scaleDivisor: '2', encoding: 'jpeg', quality: '85' }),
      true,
    );
    expect(result.draft).toMatchObject({ action: 'reduce', area: 'products', criterion: 'maxAge', statuses: [], limit: 90, unit: 'days', scaleDivisor: 2, encoding: 'jpeg', quality: 85 });
    const lossless = draftOf(form({ action: 'reduce', limit: '90', unit: 'days', scaleDivisor: '4', encoding: 'webpLossless' }), true).draft;
    expect(lossless).toMatchObject({ scaleDivisor: 4, encoding: 'webpLossless' });
    expect(lossless).not.toHaveProperty('quality');
  });

  it('refuses a reduction younger than 7 days, a quality out of range and a lossless encoding at full resolution', () => {
    const base = { action: 'reduce' as const, limit: '90', unit: 'days' as const };
    expect(draftOf(form({ ...base, limit: '6' }), true).problems).toEqual({ maxAge: 'reduceAge' });
    expect(draftOf(form({ ...base, limit: '1', unit: 'weeks' }), true).problems).toBeNull();
    expect(draftOf(form({ ...base, quality: '59' }), true).problems).toEqual({ quality: 'qualityRange' });
    expect(draftOf(form({ ...base, quality: '96' }), true).problems).toEqual({ quality: 'qualityRange' });
    expect(draftOf(form({ ...base, scaleDivisor: '1', encoding: 'webpLossless' }), true).problems).toEqual({ encoding: 'losslessNeedsScale' });
  });

  it('states a reduction', () => {
    expect(sentence('en', { action: 'reduce', area: 'all', limit: 90, unit: 'days', every: 1, everyUnit: 'hours', scaleDivisor: '2', encoding: 'jpeg', quality: 85 })).toBe(
      'Reduce the fidelity of received files of any satellite, any type, older than 90 days, resolution divided by 2, JPEG quality 85, checked every 1 hour.',
    );
  });

  it('sends a rule only for the derived versions', () => {
    expect(draftOf(form({ area: 'derived', rule: 'fc' }), true).draft).toMatchObject({ rule: 'fc' });
    expect(draftOf(form({ area: 'products', rule: 'fc' }), true).draft).not.toHaveProperty('rule');
  });
});

describe('the policy in plain words', () => {
  it('says the example of the task, in English', () => {
    expect(
      sentence('en', {
        satellites: ['goes-19', 'goes-18'],
        productTypes: ['emwin-text', 'unhandled-dcs'],
        criterion: 'maxAge',
        limit: 12,
        unit: 'hours',
        every: 1,
        everyUnit: 'hours',
      }),
    ).toBe('Delete received files of GOES-19 and GOES-18, types EMWIN text and DCS, older than 12 hours, checked every 1 hour.');
  });

  it('says all and any when nothing is chosen, and the status, size and count when they are', () => {
    expect(sentence('en', { limit: 30, unit: 'days', every: 6, everyUnit: 'hours' })).toBe(
      'Delete received files of any satellite, any type, older than 30 days, checked every 6 hours.',
    );
    expect(sentence('en', { statuses: ['incomplete'], limit: 5, unit: 'minutes', every: 5, everyUnit: 'minutes' })).toBe(
      'Delete received files of any satellite, any type, only incomplete, older than 5 minutes, checked every 5 minutes.',
    );
    expect(sentence('en', { criterion: 'maxTotalMib', limit: 10, sizeUnit: 'GiB', every: 1, everyUnit: 'days' })).toBe(
      'Delete received files of any satellite, any type, beyond the newest 10 GiB, checked every 1 day.',
    );
    expect(sentence('en', { criterion: 'maxFiles', limit: 1, every: 2, everyUnit: 'weeks' })).toBe(
      'Delete received files of any satellite, any type, beyond the newest 1 file, checked every 2 weeks.',
    );
    expect(sentence('en', { area: 'derived', rule: 'fc', limit: 7, unit: 'days', every: 1, everyUnit: 'hours' })).toBe(
      'Delete derived versions of any satellite, any type, made by the rule fc, older than 7 days, checked every 1 hour.',
    );
  });

  it('does not invent a number that is not valid yet, and states a compaction', () => {
    expect(sentence('en', { limit: null, every: null })).toBe('Delete received files of any satellite, any type.');
    expect(sentence('en', { action: 'compactLossless', area: 'all', statuses: ['complete'], limit: 30, unit: 'days', every: 1, everyUnit: 'hours' })).toBe(
      'Compact (lossless) received files of any satellite, any type, older than 30 days, checked every 1 hour.',
    );
  });

  it('is said in Brazilian Portuguese too', () => {
    expect(
      sentence('pt-BR', {
        satellites: ['goes-19', 'goes-18'],
        productTypes: ['emwin-text', 'unhandled-dcs'],
        limit: 12,
        unit: 'hours',
        every: 1,
        everyUnit: 'hours',
      }),
    ).toBe('Apagar os arquivos recebidos de GOES-19 e GOES-18, dos tipos Texto EMWIN e DCS, com mais de 12 horas, verificando a cada 1 hora.');
  });
});

describe('the product types of the form', () => {
  const listed: RetentionProductType[] = [
    { productType: 'image-abi', group: 'images', count: 3, bytes: 1, deliverable: true },
    { productType: 'emwin-text', group: 'other', count: 0, bytes: 0, deliverable: true },
  ];

  it('keeps a type the policy names even when no list has it, in the other group', () => {
    const choices = typeChoices(listed, ['old-type', 'image-abi']);
    expect(choices.map((item) => item.productType)).toEqual(['image-abi', 'emwin-text', 'old-type']);
    expect(choices[2]).toMatchObject({ group: 'other', count: 0, deliverable: false });
  });

  it('lists the types of one group for the ready choices', () => {
    expect(typesOfGroup(listed, 'images')).toEqual(['image-abi']);
    expect(typesOfGroup(listed, 'other')).toEqual(['emwin-text']);
  });
});
