// SPDX-License-Identifier: GPL-3.0-or-later

import {
  CRITERION_KEYS,
  PERIOD_UNITS,
  REDUCE_ENCODINGS,
  REDUCE_QUALITY_MAX,
  REDUCE_QUALITY_MIN,
  RETENTION_ACTIONS,
  RETENTION_AREAS,
  RETENTION_STATUSES,
  actsByAgeOnly,
  type CriterionKey,
  type PeriodUnit,
  type ReduceEncoding,
  type RetentionAction,
  type RetentionArea,
  type RetentionProductType,
  type RetentionStatusName,
} from '../../api/retention';
import type { Translator } from '../../i18n/translate';
import type { RuleChoice, SatelliteChoice } from '../configuration/RetentionPolicyForm';
import { SIZE_UNITS, typeChoices, typeLabel, wholeNumber, type PolicyForm, type SizeUnit } from '../configuration/retentionModel';
import type { SettingCondition, SettingField, SettingsGroup, SettingValue } from '../../shared/collection';

/** What the Settings section offers to choose from (task 257). */
export interface PolicyChoices {
  readonly satellites: readonly SatelliteChoice[];
  readonly types: readonly RetentionProductType[];
  readonly rules: readonly RuleChoice[];
}

/**
 * The options of the Settings section of a policy. The number of each criterion has its own field,
 * named by the criterion key, so a problem found before sending or by the server (`maxAge`,
 * `maxTotalMib`, `maxFiles`, `schedule`) lands on the field that holds it.
 */
export const POLICY_OPTIONS = [
  'id',
  'name',
  'action',
  'scaleDivisor',
  'encoding',
  'quality',
  'area',
  'satellites',
  'productTypes',
  'statuses',
  'rule',
  'criterion',
  'maxAge',
  'unit',
  'maxTotalMib',
  'sizeUnit',
  'maxFiles',
  'schedule',
  'everyUnit',
] as const;

type ValueOf = (option: string) => SettingValue | undefined;

const deleting = (valueOf: ValueOf) => valueOf('action') === 'delete';
const reducing = (valueOf: ValueOf) => valueOf('action') === 'reduce';
const jpeg = (valueOf: ValueOf) => reducing(valueOf) && valueOf('encoding') === 'jpeg';
/** An age is the criterion of a compaction and of a reduction, whatever the criterion field holds. */
const byAge: SettingCondition = (valueOf) => !deleting(valueOf) || valueOf('criterion') === 'maxAge';
const by =
  (criterion: CriterionKey): SettingCondition =>
  (valueOf) =>
    deleting(valueOf) && valueOf('criterion') === criterion;

/** The sentence under the action: what it does, and what it cannot undo. */
function actionHelp(t: Translator['t'], action: RetentionAction): string {
  if (action === 'compactLossless') return t('retention.form.compactHelp');
  if (action === 'reduce') return t('retention.form.reduceHelp');
  return t('retention.form.deleteHelp');
}

/** The number of the criterion as stored, for its own field; the other criteria start empty. */
function limitOf(form: PolicyForm, criterion: CriterionKey): SettingValue {
  if (form.criterion !== criterion) return '';
  return wholeNumber(form.limit) ?? form.limit;
}

/**
 * The fields of the policy editor (task 257) in four groups, for the Settings section of a policy
 * (task 339, ADR-038 decision 6): every choice a list or a drop-down, numbers the only typed values.
 * A field that does not apply is not drawn: the area, the status and the criterion of a compaction
 * (it acts on the received products, by age), the rule of the received products.
 */
export function policySettingsGroups(t: Translator['t'], form: PolicyForm, choices: PolicyChoices): SettingsGroup[] {
  const key = (option: string) => `storage.retentionPolicies.${form.id}.${option}`;
  // The screen is advanced as a whole (ADR-026): every field it draws is shown.
  const field = (option: (typeof POLICY_OPTIONS)[number], rest: Omit<SettingField, 'key' | 'option' | 'mode'>): SettingField => ({
    key: key(option),
    option,
    mode: 'simple',
    ...rest,
  });
  const choice = <V extends string>(values: readonly V[], label: (value: V) => string) => ({
    type: 'choice' as const,
    choices: values.map((value) => ({ value, label: label(value) })),
  });
  const listed = typeChoices(choices.types, form.productTypes);
  const satelliteChoices = [
    ...choices.satellites.map((item) => ({ value: item.id, label: item.name })),
    // A satellite the policy names that no profile describes stays visible and removable.
    ...form.satellites.filter((id) => !choices.satellites.some((item) => item.id === id)).map((id) => ({ value: id, label: id })),
  ];
  const rules = [
    { value: '', label: t('retention.form.allRules') },
    ...choices.rules.map((rule) => ({ value: rule.id, label: rule.name })),
    ...(form.rule !== '' && !choices.rules.some((rule) => rule.id === form.rule) ? [{ value: form.rule, label: form.rule }] : []),
  ];
  const units = (unit: PeriodUnit) => t(`retention.unitPlural.${unit}`);

  return [
    {
      id: 'policy',
      label: t('retentionPolicies.group.policy'),
      fields: [
        // The identifier names the policy in the configuration and in the address: it is not changed.
        field('id', { label: t('retention.form.id'), control: { type: 'choice', choices: [{ value: form.id, label: form.id }] }, value: form.id }),
        field('name', { label: t('retention.form.name'), control: { type: 'text', maxLength: 64 }, value: form.name }),
        field('action', {
          label: t('retention.form.action'),
          help: actionHelp(t, form.action),
          control: choice(RETENTION_ACTIONS, (action) => t(`retention.actionNames.${action}`)),
          value: form.action,
        }),
        field('scaleDivisor', {
          label: t('retention.form.scaleDivisor'),
          control: choice(['1', '2', '4'] as const, (divisor) => t(`retention.form.scaleDivisorName.${divisor}`)),
          value: form.scaleDivisor,
          shownWhen: reducing,
        }),
        field('encoding', {
          label: t('retention.form.encoding'),
          control: choice(REDUCE_ENCODINGS, (encoding) => t(`retention.form.encodingName.${encoding}`)),
          value: form.encoding,
          shownWhen: reducing,
        }),
        field('quality', {
          label: t('retention.form.quality'),
          control: { type: 'number', min: REDUCE_QUALITY_MIN, max: REDUCE_QUALITY_MAX, step: 1 },
          value: wholeNumber(form.quality) ?? form.quality,
          shownWhen: jpeg,
        }),
      ],
    },
    {
      id: 'files',
      label: t('retentionPolicies.group.files'),
      fields: [
        field('area', {
          label: t('retention.form.area'),
          control: choice(RETENTION_AREAS, (area) => t(`retention.area.${area}`)),
          value: form.area,
          shownWhen: deleting,
        }),
        field('satellites', {
          label: t('retention.form.satellites'),
          help: t('retention.form.satellitesHelp'),
          control: {
            type: 'choices',
            groups: [{ choices: satelliteChoices }],
            allLabel: t('retention.form.allSatellites'),
            emptyText: t('retention.form.noSatellites'),
          },
          value: form.satellites,
        }),
        field('productTypes', {
          label: t('retention.form.productTypes'),
          help: t('retention.form.productTypesHelp'),
          control: {
            type: 'choices',
            groups: (['images', 'other'] as const)
              .map((group) => ({
                title: t(`retention.typeGroups.${group}`),
                choices: listed
                  .filter((item) => item.group === group)
                  .map((item) => ({
                    value: item.productType,
                    label: typeLabel(t, item.productType),
                    hint:
                      item.count > 0
                        ? t('retention.form.typeCount', { count: item.count })
                        : item.deliverable
                          ? undefined
                          : t('retention.form.typeNotListed'),
                  })),
              }))
              .filter((group) => group.choices.length > 0),
            allLabel: t('retention.form.allTypes'),
            emptyText: t('retention.form.noTypes'),
          },
          value: form.productTypes,
        }),
        field('statuses', {
          label: t('retention.form.statuses'),
          help: t('retention.form.statusesHelp'),
          control: {
            type: 'choices',
            groups: [{ choices: RETENTION_STATUSES.map((status) => ({ value: status, label: t(`retention.statusNames.${status}`) })) }],
            allLabel: t('retention.form.allStatuses'),
          },
          value: form.statuses,
          shownWhen: deleting,
        }),
        field('rule', {
          label: t('retention.form.rule'),
          help: t('retention.form.ruleHelp'),
          control: { type: 'choice', choices: rules },
          value: form.rule,
          // A rule selects derived versions (task 249): it has no meaning for the received products.
          shownWhen: (valueOf) => deleting(valueOf) && valueOf('area') !== 'products',
        }),
      ],
    },
    {
      id: 'limit',
      label: t('retentionPolicies.group.limit'),
      fields: [
        field('criterion', {
          label: t('retention.form.criterion'),
          control: choice(CRITERION_KEYS, (criterion) => t(`retention.criteria.${criterion}`)),
          value: form.criterion,
          shownWhen: deleting,
        }),
        field('maxAge', { label: t('retention.limits.maxAge'), control: { type: 'number', min: 1, step: 1 }, value: limitOf(form, 'maxAge'), shownWhen: byAge }),
        field('unit', { label: t('retention.form.ageUnit'), control: choice(PERIOD_UNITS, units), value: form.unit, shownWhen: byAge }),
        field('maxTotalMib', {
          label: t('retention.limits.maxTotalMib'),
          control: { type: 'number', min: 1, step: 1 },
          value: limitOf(form, 'maxTotalMib'),
          shownWhen: by('maxTotalMib'),
        }),
        field('sizeUnit', {
          label: t('retention.form.sizeUnit'),
          control: choice(SIZE_UNITS, (unit) => unit),
          value: form.sizeUnit,
          shownWhen: by('maxTotalMib'),
        }),
        field('maxFiles', {
          label: t('retention.limits.maxFiles'),
          control: { type: 'number', min: 1, step: 1 },
          value: limitOf(form, 'maxFiles'),
          shownWhen: by('maxFiles'),
        }),
      ],
    },
    {
      id: 'schedule',
      label: t('retentionPolicies.group.schedule'),
      fields: [
        field('schedule', {
          label: t('retention.form.every'),
          help: t('retention.form.everyHelp'),
          control: { type: 'number', min: 1, step: 1 },
          value: wholeNumber(form.every) ?? form.every,
        }),
        field('everyUnit', { label: t('retention.form.everyUnit'), control: choice(PERIOD_UNITS, units), value: form.everyUnit }),
      ],
    },
  ];
}

const text = (value: SettingValue | undefined, fallback: string): string =>
  value === undefined || typeof value === 'object' ? fallback : String(value);
const list = (value: SettingValue | undefined, fallback: readonly string[]): readonly string[] =>
  value !== undefined && typeof value === 'object' ? value : fallback;

/**
 * The form of a stored policy with the changes of the Settings section, by option name, made as the
 * editor makes them: a compaction acts on the received products, by age and with no status.
 */
export function formWithChanges(form: PolicyForm, changes: Readonly<Record<string, unknown>>): PolicyForm {
  const value = (option: string) => changes[option] as SettingValue | undefined;
  const action = text(value('action'), form.action) as RetentionAction;
  const compact = actsByAgeOnly(action);
  const criterion = compact ? 'maxAge' : (text(value('criterion'), form.criterion) as CriterionKey);
  // The number of the criterion in effect: as edited, else as stored when the criterion is the stored one.
  const limit = text(value(criterion), criterion === form.criterion ? form.limit : '');
  return {
    ...form,
    name: text(value('name'), form.name),
    action,
    area: compact ? 'products' : (text(value('area'), form.area) as RetentionArea),
    satellites: list(value('satellites'), form.satellites),
    productTypes: list(value('productTypes'), form.productTypes),
    statuses: compact ? [] : (list(value('statuses'), form.statuses) as readonly RetentionStatusName[]),
    rule: text(value('rule'), form.rule),
    criterion,
    limit,
    unit: text(value('unit'), form.unit) as PeriodUnit,
    sizeUnit: text(value('sizeUnit'), form.sizeUnit) as SizeUnit,
    every: text(value('schedule'), form.every),
    everyUnit: text(value('everyUnit'), form.everyUnit) as PeriodUnit,
    scaleDivisor: text(value('scaleDivisor'), form.scaleDivisor),
    encoding: text(value('encoding'), form.encoding) as ReduceEncoding,
    quality: text(value('quality'), form.quality),
  };
}
