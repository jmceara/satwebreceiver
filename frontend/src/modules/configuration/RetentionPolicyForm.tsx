// SPDX-License-Identifier: GPL-3.0-or-later

import {
  CRITERION_KEYS,
  PERIOD_UNITS,
  REDUCE_ENCODINGS,
  RETENTION_ACTIONS,
  RETENTION_AREAS,
  RETENTION_STATUSES,
  actsByAgeOnly,
  type CriterionKey,
  type RetentionAction,
  type RetentionArea,
  type RetentionProductType,
} from '../../api/retention';
import { Alert } from '../../components/Alert';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { ChoiceList, type ChoiceGroup } from './ChoiceList';
import {
  SIZE_UNITS,
  policySentence,
  sentenceInputOf,
  typeChoices,
  typeLabel,
  type PolicyForm,
  type SizeUnit,
} from './retentionModel';

/** A satellite profile the form lists. */
export interface SatelliteChoice {
  readonly id: string;
  readonly name: string;
}

/** A rule of the enhanced products the form lists (task 249). */
export interface RuleChoice {
  readonly id: string;
  readonly name: string;
}

interface RetentionPolicyFormProps {
  readonly form: PolicyForm;
  readonly isNew: boolean;
  /** The problems to show, by field (`id`, `name`, the criterion key, `schedule`, or the server's field). */
  readonly errors: Readonly<Record<string, string>>;
  readonly onChange: (change: Partial<PolicyForm>) => void;
  readonly satellites: readonly SatelliteChoice[];
  readonly types: readonly RetentionProductType[];
  readonly rules: readonly RuleChoice[];
  /** The lists could not be loaded: the form says so, and keeps what the policy already names. */
  readonly choicesFailed: boolean;
}

/**
 * The editor of one retention policy (task 257). Every choice is a drop-down or a checkbox list
 * with *All*; the only typed things are numbers (and the identifier of a new policy). A sentence
 * under the form restates the policy in plain words.
 */
export function RetentionPolicyForm({
  form,
  isNew,
  errors,
  onChange,
  satellites,
  types,
  rules,
  choicesFailed,
}: RetentionPolicyFormProps) {
  const { t, language } = useI18n();
  const compacting = actsByAgeOnly(form.action);
  const reducing = form.action === 'reduce';
  const satelliteName = (id: string) => satellites.find((item) => item.id === id)?.name ?? id;

  const satelliteGroups: readonly ChoiceGroup<string>[] = [
    {
      choices: [
        ...satellites.map((item) => ({ value: item.id, label: item.name })),
        // A satellite the policy names that no profile describes stays visible and removable.
        ...form.satellites
          .filter((id) => !satellites.some((item) => item.id === id))
          .map((id) => ({ value: id, label: id })),
      ],
    },
  ];
  const listed = typeChoices(types, form.productTypes);
  const typeGroups: readonly ChoiceGroup<string>[] = (['images', 'other'] as const)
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
    .filter((group) => group.choices.length > 0);
  const statusGroups: readonly ChoiceGroup<string>[] = [
    { choices: RETENTION_STATUSES.map((status) => ({ value: status, label: t(`retention.statusNames.${status}`) })) },
  ];
  const sentence = policySentence(t, language, sentenceInputOf(form), satelliteName);
  const ruleOptions = [
    ...rules,
    ...(form.rule !== '' && !rules.some((rule) => rule.id === form.rule) ? [{ id: form.rule, name: form.rule }] : []),
  ];

  return (
    <>
      {errors['form'] !== undefined && (
        <Alert tone="error" title={t('retention.form.notSaved')}>
          {errors['form']}
        </Alert>
      )}
      {choicesFailed && (
        <Alert tone="attention" title={t('retention.form.choicesFailed')}>
          {t('retention.form.choicesFailedText')}
        </Alert>
      )}
      <FormGrid>
        <Field label={t('retention.form.id')} help={t('retention.form.idHelp')} error={errors['id']} required>
          {(control) => (
            <Input
              {...control}
              type="text"
              value={form.id}
              readOnly={!isNew}
              onChange={(event) => {
                onChange({ id: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('retention.form.name')} error={errors['name']} required>
          {(control) => (
            <Input
              {...control}
              type="text"
              value={form.name}
              onChange={(event) => {
                onChange({ name: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('retention.form.action')}
          help={
            reducing
              ? t('retention.form.reduceHelp')
              : compacting
                ? t('retention.form.compactHelp')
                : t('retention.form.deleteHelp')
          }
          error={errors['action']}
        >
          {(control) => (
            <Select
              {...control}
              value={form.action}
              onChange={(event) => {
                const action = event.target.value as RetentionAction;
                // A compaction and a reduction act on the received products and only by age.
                onChange(
                  actsByAgeOnly(action)
                    ? { action, area: 'products', criterion: 'maxAge', statuses: [] }
                    : { action },
                );
              }}
            >
              {RETENTION_ACTIONS.map((action) => (
                <option key={action} value={action}>
                  {t(`retention.actionNames.${action}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        {reducing && (
          <>
            <Field label={t('retention.form.scaleDivisor')} error={errors['scaleDivisor']}>
              {(control) => (
                <Select
                  {...control}
                  value={form.scaleDivisor}
                  onChange={(event) => {
                    onChange({ scaleDivisor: event.target.value });
                  }}
                >
                  {(['1', '2', '4'] as const).map((divisor) => (
                    <option key={divisor} value={divisor}>
                      {t(`retention.form.scaleDivisorName.${divisor}`)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('retention.form.encoding')} error={errors['encoding']}>
              {(control) => (
                <Select
                  {...control}
                  value={form.encoding}
                  onChange={(event) => {
                    onChange({ encoding: event.target.value as PolicyForm['encoding'] });
                  }}
                >
                  {REDUCE_ENCODINGS.map((encoding) => (
                    <option key={encoding} value={encoding}>
                      {t(`retention.form.encodingName.${encoding}`)}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            {form.encoding === 'jpeg' && (
              <Field label={t('retention.form.quality')} error={errors['quality']} required>
                {(control) => (
                  <Input
                    {...control}
                    type="text"
                    inputMode="numeric"
                    value={form.quality}
                    onChange={(event) => {
                      onChange({ quality: event.target.value });
                    }}
                  />
                )}
              </Field>
            )}
          </>
        )}
        <Field label={t('retention.form.area')} error={errors['area']}>
          {(control) => (
            <Select
              {...control}
              disabled={compacting}
              value={form.area}
              onChange={(event) => {
                onChange({ area: event.target.value as RetentionArea });
              }}
            >
              {RETENTION_AREAS.map((area) => (
                <option key={area} value={area}>
                  {t(`retention.area.${area}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t('retention.form.satellites')} help={t('retention.form.satellitesHelp')} error={errors['satellites']} wide group>
          {() => (
            <ChoiceList
              groups={satelliteGroups}
              selected={form.satellites}
              allLabel={t('retention.form.allSatellites')}
              emptyText={t('retention.form.noSatellites')}
              onChange={(satellites) => {
                onChange({ satellites });
              }}
            />
          )}
        </Field>
        <Field label={t('retention.form.productTypes')} help={t('retention.form.productTypesHelp')} error={errors['productTypes']} wide group>
          {() => (
            <ChoiceList
              groups={typeGroups}
              selected={form.productTypes}
              allLabel={t('retention.form.allTypes')}
              emptyText={t('retention.form.noTypes')}
              onChange={(productTypes) => {
                onChange({ productTypes });
              }}
            />
          )}
        </Field>
        {!compacting && (
          <Field label={t('retention.form.statuses')} help={t('retention.form.statusesHelp')} error={errors['statuses']} wide group>
            {() => (
              <ChoiceList
                groups={statusGroups}
                selected={form.statuses}
                allLabel={t('retention.form.allStatuses')}
                onChange={(statuses) => {
                  onChange({ statuses: statuses as PolicyForm['statuses'] });
                }}
              />
            )}
          </Field>
        )}
        {!compacting && form.area !== 'products' && (
          <Field label={t('retention.form.rule')} help={t('retention.form.ruleHelp')} error={errors['rule']}>
            {(control) => (
              <Select
                {...control}
                value={form.rule}
                onChange={(event) => {
                  onChange({ rule: event.target.value });
                }}
              >
                <option value="">{t('retention.form.allRules')}</option>
                {ruleOptions.map((rule) => (
                  <option key={rule.id} value={rule.id}>
                    {rule.name}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
        <Field label={t('retention.form.criterion')}>
          {(control) => (
            <Select
              {...control}
              disabled={compacting}
              value={form.criterion}
              onChange={(event) => {
                onChange({ criterion: event.target.value as CriterionKey });
              }}
            >
              {CRITERION_KEYS.map((key) => (
                <option key={key} value={key}>
                  {t(`retention.criteria.${key}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t(`retention.limits.${form.criterion}`)} error={errors[form.criterion]} required>
          {(control) => (
            <Input
              {...control}
              type="text"
              inputMode="numeric"
              value={form.limit}
              onChange={(event) => {
                onChange({ limit: event.target.value });
              }}
            />
          )}
        </Field>
        {form.criterion === 'maxAge' && (
          <Field label={t('retention.form.ageUnit')}>
            {(control) => (
              <Select
                {...control}
                value={form.unit}
                onChange={(event) => {
                  onChange({ unit: event.target.value as PolicyForm['unit'] });
                }}
              >
                {PERIOD_UNITS.map((unit) => (
                  <option key={unit} value={unit}>
                    {t(`retention.unitPlural.${unit}`)}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
        {form.criterion === 'maxTotalMib' && (
          <Field label={t('retention.form.sizeUnit')}>
            {(control) => (
              <Select
                {...control}
                value={form.sizeUnit}
                onChange={(event) => {
                  onChange({ sizeUnit: event.target.value as SizeUnit });
                }}
              >
                {SIZE_UNITS.map((unit) => (
                  <option key={unit} value={unit}>
                    {unit}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
        <Field label={t('retention.form.every')} help={t('retention.form.everyHelp')} error={errors['schedule']} required>
          {(control) => (
            <Input
              {...control}
              type="text"
              inputMode="numeric"
              value={form.every}
              onChange={(event) => {
                onChange({ every: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('retention.form.everyUnit')}>
          {(control) => (
            <Select
              {...control}
              value={form.everyUnit}
              onChange={(event) => {
                onChange({ everyUnit: event.target.value as PolicyForm['everyUnit'] });
              }}
            >
              {PERIOD_UNITS.map((unit) => (
                <option key={unit} value={unit}>
                  {t(`retention.unitPlural.${unit}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
      </FormGrid>
      <p className="retention-sentence" aria-live="polite">
        <strong>{t('retention.form.inWords')}</strong> {sentence}
      </p>
    </>
  );
}
