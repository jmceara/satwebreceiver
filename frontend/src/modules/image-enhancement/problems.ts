// SPDX-License-Identifier: GPL-3.0-or-later

import type { FieldProblem } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/**
 * The messages the server gives for an invalid chain (`image.invalid_chain`) are stable English sentences. Each
 * known one has a translated text; one this table does not know is shown as the server wrote it, never dropped.
 */
const KNOWN: Readonly<Record<string, TranslationKey>> = {
  'The operation has no such parameter.': 'imageEnhancement.serverProblems.unknownParameter',
  'The value is not of the type of the parameter.': 'imageEnhancement.serverProblems.wrongType',
  'The value is outside what the parameter accepts.': 'imageEnhancement.serverProblems.outOfRange',
  'No operation has this identifier.': 'imageEnhancement.serverProblems.unknownOperation',
  'This version of the operation is not known.': 'imageEnhancement.serverProblems.unknownVersion',
  'The step leaves no image.': 'imageEnhancement.serverProblems.noImage',
  'The chain has no step.': 'imageEnhancement.serverProblems.emptyChain',
  'the black point must be below the white point': 'imageEnhancement.serverProblems.blackBelowWhite',
  'the points are closer than one level at this bit depth': 'imageEnhancement.serverProblems.pointsTooClose',
  'the margins of a side must leave part of the image': 'imageEnhancement.serverProblems.marginsLeaveImage',
};

/** Messages the server continues after a fixed opening; the opening identifies them. */
const KNOWN_PREFIXES: readonly (readonly [string, TranslationKey])[] = [
  ['This step needs the physical values of the pixels', 'imageEnhancement.serverProblems.needsPhysicalValues'],
  ['This step needs the navigation of the image', 'imageEnhancement.serverProblems.needsNavigation'],
];

/**
 * Codes of the recipe rules (task 104) that say why a step may not be in a chain of a composition: the message the server
 * writes for them is a sentence of the rule, so the code identifies them.
 */
const KNOWN_CODES: Readonly<Record<string, TranslationKey>> = {
  colour_operation: 'imageEnhancement.composition.problem.colour_operation',
  geometry_in_role_chain: 'imageEnhancement.composition.problem.geometry_in_role_chain',
  operation_not_composable: 'imageEnhancement.composition.problem.operation_not_composable',
};

/** The text of a problem the server named for a field of the chain. */
export function useProblemText(): (problem: FieldProblem) => string {
  const { t } = useI18n();
  return (problem) => {
    const key = KNOWN_CODES[problem.code] ?? KNOWN[problem.message] ?? KNOWN_PREFIXES.find(([prefix]) => problem.message.startsWith(prefix))?.[1];
    return key === undefined ? problem.message : t(key);
  };
}
