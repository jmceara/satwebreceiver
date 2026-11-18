// SPDX-License-Identifier: GPL-3.0-or-later

import type { Reason } from '../../api/composition';
import type { FieldProblem } from '../../api/types';
import { useI18n } from '../../i18n/useI18n';
import { reasonCode, recipeProblemCode } from './composition';

/**
 * The text of the reason a file cannot be a source (`source_incomplete`, `time_apart`, ...): translated by its code, with
 * the sentence of the server for a code this screen does not know, so nothing is hidden or reworded into something it was not.
 */
export function useReasonText(): (reason: Pick<Reason, 'code' | 'message'>, channel: string, seconds: number) => string {
  const { t } = useI18n();
  return (reason, channel, seconds) => {
    const code = reasonCode(reason);
    return code === null ? reason.message : t(`imageEnhancement.composition.reason.${code}`, { channel, seconds });
  };
}

/** The text of a problem the server named for a member of the recipe (`image.invalid_recipe`): by its code, else its sentence. */
export function useRecipeProblemText(): (problem: Pick<FieldProblem, 'code' | 'message'>) => string {
  const { t } = useI18n();
  return (problem) => {
    const code = recipeProblemCode(problem);
    return code === null ? problem.message : t(`imageEnhancement.composition.problem.${code}`);
  };
}
