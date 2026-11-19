// SPDX-License-Identifier: GPL-3.0-or-later

import type { CompositeExample } from '../../api/composite';
import type { FieldProblem } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { parseSlot } from './composite';
import { useReasonText, useRecipeProblemText } from './reasons';

/**
 * The name of a slot a person reads (task 247): `Base · Red · Channel 2` for `base.red`, `Top · Channel 15` for `top`. A
 * label this screen does not know is shown as the server wrote it.
 */
export function useSlotLabel(): (slot: string, channel?: string | null) => string {
  const { t } = useI18n();
  return (slot, channel) => {
    const parsed = parseSlot(slot);
    if (parsed === null) return channel === undefined || channel === null ? slot : `${slot} · ${t('gallery.channel', { channel })}`;
    return [
      t(parsed.part === 'top' ? 'imageEnhancement.composite.slot.top' : 'imageEnhancement.composite.slot.base'),
      parsed.role === null ? null : t(`imageEnhancement.composition.role.${parsed.role}`),
      channel === undefined || channel === null ? null : t('gallery.channel', { channel }),
    ]
      .filter((part): part is string => part !== null)
      .join(' · ');
  };
}

/** What the title and the note of a built-in recipe read as: the translation of its identifier, else what the server sent. */
export function useCompositeExampleText(): (example: CompositeExample) => {
  readonly title: string;
  readonly note: string;
} {
  const { t, has } = useI18n();
  return (example) => {
    const base = `imageEnhancement.composite.examples.${example.id}`;
    return {
      title: has(`${base}.title`) ? t(`${base}.title` as TranslationKey) : example.title,
      note: has(`${base}.note`) ? t(`${base}.note` as TranslationKey) : example.note,
    };
  };
}

/**
 * The text of a problem the server named in a composite recipe (`image.invalid_recipe`): by its place and code, and the
 * sentence of the server for a problem this screen has no text for, so nothing is hidden or reworded into something else.
 */
export function useCompositeProblemText(): (problem: Pick<FieldProblem, 'field' | 'code' | 'message'>) => string {
  const { t } = useI18n();
  const recipeProblem = useRecipeProblemText();
  return (problem) => {
    if (problem.field === 'mode.key' && problem.code === 'step') return t('imageEnhancement.composite.problem.noTransparency');
    if (problem.field === 'mode' && problem.code === 'invalid_combination') return t('imageEnhancement.composite.problem.twilightOrder');
    if (problem.field.startsWith('mode.') && problem.code === 'parameter') return t('imageEnhancement.composite.problem.parameter');
    return recipeProblem(problem);
  };
}

/**
 * The text of the reason a file cannot be a source of a composite: the reasons of an RGB composition, except two that
 * name the red source, which a composite does not have.
 */
export function useCompositeReasonText(): (reason: Pick<FieldProblem, 'code' | 'message'>, channel: string, seconds: number) => string {
  const { t } = useI18n();
  const reasonText = useReasonText();
  return (reason, channel, seconds) => {
    if (reason.code === 'satellite_different') return t('imageEnhancement.composite.reason.satellite_different');
    if (reason.code === 'region_different') return t('imageEnhancement.composite.reason.region_different');
    return reasonText(reason, channel, seconds);
  };
}
