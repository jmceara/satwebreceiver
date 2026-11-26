// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState, type ReactNode } from 'react';

import { isApiClientError } from '../../api/errors';
import type {
  PeriodUnit,
  RetentionApi,
  RetentionPolicy,
  RetentionPolicyDraft,
  RetentionPreview,
} from '../../api/retention';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { formatBytes } from '../../components/bytes';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { APPLICATION_RETENTION } from './applicationRetention';
import { SIZE_FACTOR, typesOfGroup, wholeNumber, type SizeUnit } from './retentionModel';
import { useRetentionChoices } from './useRetentionChoices';

/**
 * The identifiers of the policies the Simple mode creates (task 257). They are ordinary policies,
 * listed in the Advanced mode under these names; the Simple mode never keeps a rule of its own.
 */
export const SIMPLE_POLICY_IDS = {
  nonImages: 'simple-non-images',
  incomplete: 'simple-incomplete-images',
  oldImages: 'simple-old-images',
  sizeCap: 'simple-size-cap',
} as const;

type ChoiceId = keyof typeof SIMPLE_POLICY_IDS;

/**
 * "Any age" is the shortest age the server accepts: the files stored in the last minutes (and any
 * product still in reception) are protected by the retention itself.
 */
const ANY_AGE = { value: 5, unit: 'minutes' } as const;

/** The age units the Simple form offers. */
const SIMPLE_AGE_UNITS = ['days', 'weeks'] as const satisfies readonly PeriodUnit[];
type SimpleAgeUnit = (typeof SIMPLE_AGE_UNITS)[number];

/** The most polls (one second apart) *Delete now* waits for its run to end. */
const MAX_POLLS = 120;

const delay = (ms: number) =>
  new Promise<void>((resolve) => {
    setTimeout(resolve, ms);
  });

interface Pending {
  readonly choice: ChoiceId;
  readonly policy: RetentionPolicy;
  readonly preview: RetentionPreview;
}

/** An age as the Simple form shows it: days or weeks. */
function simpleAge(policy: RetentionPolicy | undefined, fallback: { value: number; unit: SimpleAgeUnit }) {
  const age = policy?.maxAge;
  if (age === undefined) return fallback;
  if (age.unit === 'days' || age.unit === 'weeks') return { value: age.value, unit: age.unit };
  const days = Math.max(1, Math.ceil((age.value * (age.unit === 'hours' ? 60 : 1)) / 1_440));
  return { value: days, unit: 'days' as const };
}

/** A total size as the Simple form shows it, in GiB (a rounded-up whole number of GiB). */
function simpleGib(policy: RetentionPolicy | undefined, fallback: number): number {
  return policy?.maxTotalMib === undefined ? fallback : Math.max(1, Math.ceil(policy.maxTotalMib / SIZE_FACTOR.GiB));
}

/**
 * The retention of the Simple mode (task 257): a short list of ready choices with a switch each, no
 * typing but a number. A choice is an ordinary retention policy (visible in the Advanced mode,
 * never a hidden rule), created disabled and enabled only after its preview: switching a choice on
 * saves the policy, shows *This would delete N files (X MiB)*, and nothing is deleted until
 * *Delete now* or *Keep deleting automatically* confirms it.
 */
export function SimpleRetentionPanel({
  api = APPLICATION_RETENTION,
  onChanged,
  keepOnlyImages,
  pollMs = 1_000,
}: {
  readonly api?: RetentionApi | undefined;
  readonly onChanged?: (() => void) | undefined;
  /** `storage.keepOnlyImages` is on: new files that are not images are no longer stored. */
  readonly keepOnlyImages?: boolean | undefined;
  /** How often *Delete now* looks for the end of its run. */
  readonly pollMs?: number | undefined;
}) {
  const { t, formatNumber } = useI18n();
  const toasts = useToast();
  const canManage = useCan('storage.manage');
  const loadStatus = useCallback((signal: AbortSignal) => api.getRetention({ signal }), [api]);
  const status = useRequest(loadStatus);
  const choices = useRetentionChoices(api);
  const [pending, setPending] = useState<Pending | null>(null);
  const [busy, setBusy] = useState<ChoiceId | null>(null);
  const [problem, setProblem] = useState<{ readonly choice: ChoiceId; readonly text: string } | null>(null);
  const [days, setDays] = useState<{ value: string; unit: SimpleAgeUnit } | null>(null);
  const [gib, setGib] = useState<string | null>(null);

  const policyOf = (choice: ChoiceId): RetentionPolicy | undefined =>
    status.data?.policies.find((policy) => policy.id === SIMPLE_POLICY_IDS[choice]);
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const fail = (choice: ChoiceId | null, error: unknown) => {
    const text = isApiClientError(error) ? error.message : t('retention.failed');
    if (choice === null) toasts.notify({ role: 'error', message: text });
    else setProblem({ choice, text });
  };
  const changed = () => {
    status.reload();
    onChanged?.();
  };

  const nonImageTypes = typesOfGroup(choices.types, 'other');
  const imageTypes = typesOfGroup(choices.types, 'images');
  const oldAge = days ?? { value: String(simpleAge(policyOf('oldImages'), { value: 30, unit: 'days' }).value), unit: simpleAge(policyOf('oldImages'), { value: 30, unit: 'days' }).unit };
  const capGib = gib ?? String(simpleGib(policyOf('sizeCap'), 10));

  /** The ordinary policy each choice stands for. `null`: the choice cannot be made yet. */
  const draftOf = (choice: ChoiceId): RetentionPolicyDraft | null => {
    const base = { area: 'products', action: 'delete', satellites: [], statuses: [], schedule: null } as const;
    switch (choice) {
      case 'nonImages':
        return nonImageTypes.length === 0
          ? null
          : { ...base, name: t('retention.simple.nonImages'), productTypes: nonImageTypes, criterion: 'maxAge', limit: ANY_AGE.value, unit: ANY_AGE.unit };
      case 'incomplete':
        return {
          ...base,
          name: t('retention.simple.incomplete'),
          productTypes: imageTypes,
          statuses: ['incomplete'],
          criterion: 'maxAge',
          limit: ANY_AGE.value,
          unit: ANY_AGE.unit,
        };
      case 'oldImages': {
        const value = wholeNumber(oldAge.value);
        return value === null || imageTypes.length === 0
          ? null
          : { ...base, name: t('retention.simple.oldImages'), productTypes: imageTypes, criterion: 'maxAge', limit: value, unit: oldAge.unit };
      }
      case 'sizeCap': {
        const value = wholeNumber(capGib);
        return value === null
          ? null
          : { ...base, name: t('retention.simple.sizeCap'), productTypes: [], criterion: 'maxTotalMib', limit: value * SIZE_FACTOR.GiB };
      }
    }
  };

  /** Switch on: save the policy disabled and show what it would delete. */
  const choose = async (choice: ChoiceId) => {
    const draft = draftOf(choice);
    if (draft === null) {
      setProblem({ choice, text: t(choice === 'oldImages' || choice === 'sizeCap' ? 'retention.form.limitInvalid' : 'retention.simple.noTypes') });
      return;
    }
    setProblem(null);
    setBusy(choice);
    try {
      const policy = await api.saveRetentionPolicy(SIMPLE_POLICY_IDS[choice], draft);
      const preview = await api.previewRetentionPolicy(policy.id, 1);
      setPending({ choice, policy, preview });
      status.reload();
    } catch (error) {
      fail(choice, error);
    } finally {
      setBusy(null);
    }
  };

  /** Switch off: disable the policy; it stays saved. */
  const switchOff = async (choice: ChoiceId) => {
    setProblem(null);
    setBusy(choice);
    try {
      await api.disableRetentionPolicy(SIMPLE_POLICY_IDS[choice]);
      toasts.notify({ role: 'success', message: t('retention.disabled') });
      changed();
    } catch (error) {
      fail(choice, error);
    } finally {
      setBusy(null);
    }
  };

  /** *Keep deleting automatically*: enable after the preview, and apply it now. */
  const keepAutomatically = async () => {
    if (pending === null) return;
    const { choice, policy, preview } = pending;
    setBusy(choice);
    try {
      await api.enableRetentionPolicy(policy.id, preview.digest);
      if (preview.count > 0) await api.runRetentionPolicy(policy.id, preview.digest);
      toasts.notify({ role: 'success', message: t('retention.simple.automatic') });
      setPending(null);
      changed();
    } catch (error) {
      fail(choice, error);
    } finally {
      setBusy(null);
    }
  };

  /** *Delete now*: enable after the preview, run it, and switch it off when the run ends. */
  const deleteNow = async () => {
    if (pending === null) return;
    const { choice, policy, preview } = pending;
    setBusy(choice);
    try {
      const before = new Set((await api.getRetentionRuns(10, 0)).items.map((run) => run.id));
      await api.enableRetentionPolicy(policy.id, preview.digest);
      await api.runRetentionPolicy(policy.id, preview.digest);
      let finished = null;
      for (let poll = 0; poll < MAX_POLLS && finished === null; poll += 1) {
        await delay(pollMs);
        const runs = await api.getRetentionRuns(10, 0);
        finished = runs.items.find((run) => run.policyId === policy.id && !before.has(run.id) && run.outcome !== null) ?? null;
      }
      if (finished === null) {
        // Still running: it stays on, visibly, and the person can switch it off.
        toasts.notify({ role: 'attention', message: t('retention.simple.stillRunning') });
      } else {
        await api.disableRetentionPolicy(policy.id);
        toasts.notify({
          role: finished.outcome === 'completed' ? 'success' : 'error',
          message: t('retention.simple.deleted', { count: finished.filesRemoved, size: bytes(finished.bytesReleased) }),
        });
      }
      setPending(null);
      changed();
    } catch (error) {
      fail(choice, error);
    } finally {
      setBusy(null);
    }
  };

  const renderChoice = (choice: ChoiceId, extra: ReactNode, help: string, disabledReason?: string) => {
    const policy = policyOf(choice);
    const on = policy?.enabled === true;
    const label = t(`retention.simple.${choice}`);
    const isPending = pending?.choice === choice;
    return (
      <li key={choice} className="retention-choice">
        <Switch
          label={label}
          help={disabledReason ?? help}
          checked={on || isPending}
          disabled={busy !== null || disabledReason !== undefined || (isPending && !on)}
          onChange={(event) => {
            if (event.target.checked) void choose(choice);
            else if (isPending) setPending(null);
            else void switchOff(choice);
          }}
        />
        {extra}
        {problem?.choice === choice && (
          <Alert tone="error" title={t('retention.form.notSaved')}>
            {problem.text}
          </Alert>
        )}
        {isPending && (
          <Alert
            tone="attention"
            title={
              pending.preview.count === 0
                ? t('retention.simple.nothing')
                : t('retention.simple.wouldDelete', { count: pending.preview.count, size: bytes(pending.preview.totalBytes) })
            }
          >
            <p>{t('retention.simple.confirmHelp')}</p>
            <div className="structured-actions">
              {pending.preview.count > 0 && (
                <Button variant="danger" disabled={busy !== null} onClick={() => void deleteNow()}>
                  {t('retention.simple.deleteNow')}
                </Button>
              )}
              <Button variant="primary" disabled={busy !== null} onClick={() => void keepAutomatically()}>
                {t('retention.simple.keepDeleting')}
              </Button>
              <Button
                disabled={busy !== null}
                onClick={() => {
                  setPending(null);
                }}
              >
                {t('common.cancel')}
              </Button>
            </div>
          </Alert>
        )}
        {on && !isPending && (
          <p className="field-help">{t('retention.simple.isOn')}</p>
        )}
      </li>
    );
  };

  const locked = (choice: ChoiceId) => policyOf(choice)?.enabled === true || pending?.choice === choice;

  return (
    <section className="retention" aria-labelledby="simple-retention-title">
      <h3 id="simple-retention-title" className="sdr-heading">
        {t('retention.simple.title')}
      </h3>
      <p className="field-help">{t('retention.simple.intro')}</p>
      {keepOnlyImages === true && <p className="field-help">{t('retention.simple.keepOnlyImagesNote')}</p>}
      {(status.status === 'loading' || choices.loading) && status.data === null && <LoadingIndicator />}
      {status.status === 'error' && (
        <Alert tone="error" title={t('retention.unavailable')}>
          {isApiClientError(status.error) ? status.error.message : t('retention.failed')}
        </Alert>
      )}
      {choices.failed && (
        <Alert tone="attention" title={t('retention.form.choicesFailed')}>
          {t('retention.form.choicesFailedText')}
        </Alert>
      )}
      {status.data !== null && !canManage && <p className="field-help">{t('retention.simple.viewOnly')}</p>}
      {status.data !== null && canManage && (
        <>
          <ul className="retention-choices">
            {renderChoice(
              'nonImages',
              null,
              t('retention.simple.nonImagesHelp', { count: nonImageTypes.length }),
              nonImageTypes.length === 0 && !choices.loading ? t('retention.simple.noTypes') : undefined,
            )}
            {renderChoice('incomplete', null, t('retention.simple.incompleteHelp'))}
            {renderChoice(
              'oldImages',
              <div className="retention-choice-inputs">
                <label>
                  <span className="field-help">{t('retention.simple.olderThan')}</span>
                  <Input
                    type="text"
                    inputMode="numeric"
                    aria-label={t('retention.simple.ageNumber')}
                    value={oldAge.value}
                    disabled={locked('oldImages')}
                    onChange={(event) => {
                      setDays({ ...oldAge, value: event.target.value });
                    }}
                  />
                </label>
                <Select
                  aria-label={t('retention.simple.ageUnit')}
                  value={oldAge.unit}
                  disabled={locked('oldImages')}
                  onChange={(event) => {
                    setDays({ ...oldAge, unit: event.target.value as SimpleAgeUnit });
                  }}
                >
                  {SIMPLE_AGE_UNITS.map((unit) => (
                    <option key={unit} value={unit}>
                      {t(`retention.unitPlural.${unit}`)}
                    </option>
                  ))}
                </Select>
              </div>,
              t('retention.simple.oldImagesHelp'),
            )}
            {renderChoice(
              'sizeCap',
              <div className="retention-choice-inputs">
                <label>
                  <span className="field-help">{t('retention.simple.atMost')}</span>
                  <Input
                    type="text"
                    inputMode="numeric"
                    aria-label={t('retention.simple.sizeNumber')}
                    value={capGib}
                    disabled={locked('sizeCap')}
                    onChange={(event) => {
                      setGib(event.target.value);
                    }}
                  />
                </label>
                <span>{'GiB' satisfies SizeUnit}</span>
              </div>,
              t('retention.simple.sizeCapHelp'),
            )}
          </ul>
        </>
      )}
    </section>
  );
}
