// SPDX-License-Identifier: GPL-3.0-or-later

import {
  MAX_AGE_MINUTES,
  MAX_SCHEDULE_MINUTES,
  MIN_AGE_MINUTES,
  MIN_REDUCE_AGE_DAYS,
  MIN_SCHEDULE_MINUTES,
  REDUCE_QUALITY_MAX,
  REDUCE_QUALITY_MIN,
  UNIT_MINUTES,
  actsByAgeOnly,
  criterionOf,
  type CriterionKey,
  type PeriodUnit,
  type ReduceDivisor,
  type ReduceEncoding,
  type RetentionAction,
  type RetentionArea,
  type RetentionPolicy,
  type RetentionPolicyDraft,
  type RetentionProductType,
  type RetentionStatusName,
  type Schedule,
} from '../../api/retention';
import type { TranslationKey } from '../../i18n/catalog';
import type { Translator } from '../../i18n/translate';

/** The sizes the form shows; the server stores MiB. */
export const SIZE_UNITS = ['MiB', 'GiB', 'TiB'] as const;
export type SizeUnit = (typeof SIZE_UNITS)[number];
export const SIZE_FACTOR: Readonly<Record<SizeUnit, number>> = { MiB: 1, GiB: 1_024, TiB: 1_048_576 };

/** Most MiB the server accepts (1 PiB). */
const MAX_TOTAL_MIB = 2 ** 30;
const MAX_FILES = 1_000_000_000;

/** What the editor holds while a policy is edited (task 257): lists for the sets, text for the numbers. */
export interface PolicyForm {
  readonly id: string;
  readonly name: string;
  readonly action: RetentionAction;
  readonly area: RetentionArea;
  readonly satellites: readonly string[];
  readonly productTypes: readonly string[];
  readonly statuses: readonly RetentionStatusName[];
  readonly rule: string;
  readonly criterion: CriterionKey;
  /** The number of the criterion, as typed. */
  readonly limit: string;
  /** The unit of an age. */
  readonly unit: PeriodUnit;
  /** The unit of a total size. */
  readonly sizeUnit: SizeUnit;
  /** The schedule, as typed. */
  readonly every: string;
  readonly everyUnit: PeriodUnit;
  /** Of a reduction (task 224): the divisor of the width and height, as chosen. */
  readonly scaleDivisor: string;
  readonly encoding: ReduceEncoding;
  /** The JPEG quality of a reduction, as typed. */
  readonly quality: string;
}

/** A schedule of `minutes`, in the largest unit that divides it. */
export function scheduleOfMinutes(minutes: number): Schedule {
  for (const unit of ['weeks', 'days', 'hours'] as const) {
    if (minutes >= UNIT_MINUTES[unit] && minutes % UNIT_MINUTES[unit] === 0) {
      return { every: minutes / UNIT_MINUTES[unit], unit };
    }
  }
  return { every: minutes, unit: 'minutes' };
}

/** A new policy: delete received files older than 30 days, checked at the interval of the configuration. */
export function emptyForm(defaultMinutes: number): PolicyForm {
  const schedule = scheduleOfMinutes(Math.max(defaultMinutes, MIN_SCHEDULE_MINUTES));
  return {
    id: '',
    name: '',
    action: 'delete',
    area: 'products',
    satellites: [],
    productTypes: [],
    statuses: [],
    rule: '',
    criterion: 'maxAge',
    limit: '30',
    unit: 'days',
    sizeUnit: 'GiB',
    every: String(schedule.every),
    everyUnit: schedule.unit,
    scaleDivisor: '2',
    encoding: 'jpeg',
    quality: '85',
  };
}

/** The form of a stored policy; a size is shown in the largest unit that divides it exactly. */
export function formOf(policy: RetentionPolicy, defaultMinutes: number): PolicyForm {
  const { key, limit, unit } = criterionOf(policy);
  const base = emptyForm(defaultMinutes);
  const schedule = policy.schedule ?? scheduleOfMinutes(Math.max(defaultMinutes, MIN_SCHEDULE_MINUTES));
  let sizeUnit: SizeUnit = 'MiB';
  let shown = limit;
  if (key === 'maxTotalMib') {
    for (const candidate of ['TiB', 'GiB'] as const) {
      if (limit >= SIZE_FACTOR[candidate] && limit % SIZE_FACTOR[candidate] === 0) {
        sizeUnit = candidate;
        shown = limit / SIZE_FACTOR[candidate];
        break;
      }
    }
  }
  return {
    ...base,
    id: policy.id,
    name: policy.name,
    action: policy.action,
    area: policy.area,
    satellites: policy.satellites,
    productTypes: policy.productTypes,
    statuses: policy.statuses,
    rule: policy.rule ?? '',
    criterion: key,
    limit: String(shown),
    unit: unit ?? 'days',
    sizeUnit,
    every: String(schedule.every),
    everyUnit: schedule.unit,
    scaleDivisor: String(policy.scaleDivisor ?? 2),
    encoding: policy.encoding ?? 'jpeg',
    quality: String(policy.quality ?? 85),
  };
}

/** A problem found before sending; the server's own checks come back by field. */
export type FormProblem =
  | 'idInvalid'
  | 'nameRequired'
  | 'limitInvalid'
  | 'ageRange'
  | 'scheduleRange'
  | 'reduceAge'
  | 'qualityRange'
  | 'losslessNeedsScale';

/** A whole number of at least 1 as typed, or `null`. */
export function wholeNumber(text: string): number | null {
  const trimmed = text.trim();
  if (!/^\d+$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isSafeInteger(value) && value >= 1 ? value : null;
}

const IDENTIFIER = /^[a-z0-9][a-z0-9-]{0,63}$/;

/** The draft to send, or the problems by field (`id`, `name`, the criterion key, `schedule`). */
export function draftOf(
  form: PolicyForm,
  isNew: boolean,
): { readonly draft: RetentionPolicyDraft; readonly problems: null } | { readonly draft: null; readonly problems: Readonly<Record<string, FormProblem>> } {
  const problems: Record<string, FormProblem> = {};
  const reducing = form.action === 'reduce';
  const byAgeOnly = actsByAgeOnly(form.action);
  if (isNew && !IDENTIFIER.test(form.id)) problems['id'] = 'idInvalid';
  if (form.name.trim() === '') problems['name'] = 'nameRequired';
  const number = wholeNumber(form.limit);
  let limit = number ?? 0;
  const criterion = byAgeOnly ? 'maxAge' : form.criterion;
  if (number === null) {
    problems[criterion] = 'limitInvalid';
  } else if (criterion === 'maxAge') {
    const minutes = number * UNIT_MINUTES[form.unit];
    if (minutes < MIN_AGE_MINUTES || minutes > MAX_AGE_MINUTES) problems['maxAge'] = 'ageRange';
    else if (reducing && minutes < MIN_REDUCE_AGE_DAYS * UNIT_MINUTES.days) problems['maxAge'] = 'reduceAge';
  } else if (criterion === 'maxTotalMib') {
    limit = number * SIZE_FACTOR[form.sizeUnit];
    if (limit > MAX_TOTAL_MIB) problems['maxTotalMib'] = 'limitInvalid';
  } else if (number > MAX_FILES) {
    problems['maxFiles'] = 'limitInvalid';
  }
  const quality = wholeNumber(form.quality);
  if (reducing && form.encoding === 'jpeg' && (quality === null || quality < REDUCE_QUALITY_MIN || quality > REDUCE_QUALITY_MAX)) {
    problems['quality'] = 'qualityRange';
  }
  if (reducing && form.encoding === 'webpLossless' && form.scaleDivisor === '1') {
    problems['encoding'] = 'losslessNeedsScale';
  }
  const every = wholeNumber(form.every);
  const everyMinutes = every === null ? 0 : every * UNIT_MINUTES[form.everyUnit];
  if (every === null || everyMinutes < MIN_SCHEDULE_MINUTES || everyMinutes > MAX_SCHEDULE_MINUTES) {
    problems['schedule'] = 'scheduleRange';
  }
  if (Object.keys(problems).length > 0 || every === null) return { draft: null, problems };
  return {
    problems: null,
    draft: {
      name: form.name.trim(),
      action: form.action,
      area: byAgeOnly ? 'products' : form.area,
      satellites: form.satellites,
      productTypes: form.productTypes,
      statuses: byAgeOnly ? [] : form.statuses,
      // A rule selects derived versions (task 249): it has no meaning for the received products.
      ...(!byAgeOnly && form.area !== 'products' && form.rule.trim() !== '' && { rule: form.rule.trim() }),
      criterion,
      limit,
      unit: form.unit,
      schedule: { every, unit: form.everyUnit },
      ...(reducing && {
        scaleDivisor: Number(form.scaleDivisor) as ReduceDivisor,
        encoding: form.encoding,
        ...(form.encoding === 'jpeg' && { quality: quality ?? 85 }),
      }),
    },
  };
}

/** The labels the product types have in the catalog; any other type is shown as it is stored. */
const TYPE_LABELS: Readonly<Record<string, TranslationKey>> = {
  'image-abi': 'retention.typeNames.imageAbi',
  'image-nws': 'retention.typeNames.imageNws',
  'image-other': 'retention.typeNames.imageOther',
  'lrit-image': 'retention.typeNames.lritImage',
  'emwin-text': 'retention.typeNames.emwinText',
  'emwin-graphic': 'retention.typeNames.emwinGraphic',
  'emwin-unknown': 'retention.typeNames.emwinUnknown',
  'text-nws': 'retention.typeNames.textNws',
  'text-gts': 'retention.typeNames.textGts',
  'text-admin': 'retention.typeNames.textAdmin',
  'text-rendition': 'retention.typeNames.textRendition',
  'unhandled-dcs': 'retention.typeNames.dcs',
  'unhandled-other': 'retention.typeNames.otherFile',
  'lrit-emwin': 'retention.typeNames.lritEmwin',
  'lrit-text': 'retention.typeNames.lritText',
  'lrit-dcs': 'retention.typeNames.lritDcs',
  'lrit-other': 'retention.typeNames.lritOther',
};

/** The name of a product type for a person. */
export function typeLabel(t: Translator['t'], productType: string): string {
  const key = TYPE_LABELS[productType];
  return key === undefined ? productType : t(key);
}

/**
 * The product types the form lists: those of the resource, then any type the policy names that
 * the resource does not list (a policy kept from before, or a type no longer in the store), so a
 * saved choice is never hidden or silently dropped.
 */
export function typeChoices(
  listed: readonly RetentionProductType[],
  selected: readonly string[],
): readonly RetentionProductType[] {
  const known = new Set(listed.map((item) => item.productType));
  const extra = selected
    .filter((name) => !known.has(name))
    .map<RetentionProductType>((productType) => ({ productType, group: 'other', count: 0, bytes: 0, deliverable: false }));
  return [...listed, ...extra];
}

/** The types of one group (images or other), for the *Delete files that are not images* choice. */
export function typesOfGroup(listed: readonly RetentionProductType[], group: 'images' | 'other'): readonly string[] {
  return listed.filter((item) => item.group === group).map((item) => item.productType);
}

/** A list in words in the language ("A, B and C"). */
export function formatList(language: string, items: readonly string[]): string {
  return new Intl.ListFormat(language, { style: 'long', type: 'conjunction' }).format(items);
}

/** What the sentence under the form says about; every field is what the form holds now. */
export interface SentenceInput {
  readonly action: RetentionAction;
  readonly area: RetentionArea;
  readonly satellites: readonly string[];
  readonly productTypes: readonly string[];
  readonly statuses: readonly RetentionStatusName[];
  readonly rule: string;
  readonly criterion: CriterionKey;
  /** The number of the criterion, `null` while it is not a valid number. */
  readonly limit: number | null;
  readonly unit: PeriodUnit;
  readonly sizeUnit: SizeUnit;
  /** The schedule, `null` while it is not a valid number. */
  readonly every: number | null;
  readonly everyUnit: PeriodUnit;
  /** Of a reduction (task 224). */
  readonly scaleDivisor: string;
  readonly encoding: ReduceEncoding;
  readonly quality: number | null;
}

/** The sentence is the form of a stored policy and of the form being edited alike. */
export function sentenceInputOf(form: PolicyForm): SentenceInput {
  return {
    action: form.action,
    area: form.area,
    satellites: form.satellites,
    productTypes: form.productTypes,
    statuses: form.statuses,
    rule: form.rule.trim(),
    criterion: form.criterion,
    limit: wholeNumber(form.limit),
    unit: form.unit,
    sizeUnit: form.sizeUnit,
    every: wholeNumber(form.every),
    everyUnit: form.everyUnit,
    scaleDivisor: form.scaleDivisor,
    encoding: form.encoding,
    quality: wholeNumber(form.quality),
  };
}

/**
 * The policy in plain words, for example *Delete received files of GOES-19 and GOES-18, types
 * EMWIN text and DCS, older than 12 hours, checked every 1 hour.* Built from the same fields the
 * form saves, so what it says is what the policy does.
 */
export function policySentence(
  t: Translator['t'],
  language: string,
  input: SentenceInput,
  satelliteName: (id: string) => string,
): string {
  const compacting = actsByAgeOnly(input.action);
  const parts: string[] = [
    t(`retention.sentence.verb.${input.action}`),
    ' ',
    t(`retention.sentence.area.${compacting ? 'products' : input.area}`),
    input.satellites.length === 0
      ? t('retention.sentence.anySatellite')
      : t('retention.sentence.satellites', { list: formatList(language, input.satellites.map(satelliteName)) }),
    input.productTypes.length === 0
      ? t('retention.sentence.anyType')
      : t('retention.sentence.types', { list: formatList(language, input.productTypes.map((type) => typeLabel(t, type))) }),
  ];
  if (!compacting && input.statuses.length > 0) {
    parts.push(
      t('retention.sentence.statuses', {
        list: formatList(language, input.statuses.map((status) => t(`retention.statusNames.${status}`))),
      }),
    );
  }
  if (!compacting && input.area !== 'products' && input.rule !== '') {
    parts.push(t('retention.sentence.rule', { rule: input.rule }));
  }
  if (input.limit !== null) {
    if (input.criterion === 'maxAge' || compacting) {
      parts.push(t('retention.sentence.maxAge', { count: input.limit, unit: t(`retention.units.${input.unit}`, { count: input.limit }) }));
    } else if (input.criterion === 'maxTotalMib') {
      parts.push(t('retention.sentence.maxTotalMib', { size: `${String(input.limit)} ${input.sizeUnit}` }));
    } else {
      parts.push(t('retention.sentence.maxFiles', { count: input.limit }));
    }
  }
  if (input.action === 'reduce') {
    parts.push(
      input.encoding === 'jpeg'
        ? t('retention.sentence.reduceJpeg', { divisor: input.scaleDivisor, quality: input.quality ?? '?' })
        : t('retention.sentence.reduceLossless', { divisor: input.scaleDivisor }),
    );
  }
  if (input.every !== null) {
    parts.push(
      t('retention.sentence.schedule', {
        count: input.every,
        unit: t(`retention.units.${input.everyUnit}`, { count: input.every }),
      }),
    );
  }
  return `${parts.join('')}.`;
}
