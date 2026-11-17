// SPDX-License-Identifier: GPL-3.0-or-later

import type { ProductCompleteness, ProductCoverage, ProductStatus } from '../api/types';
import type { TranslationKey } from '../i18n/catalog';
import type { useI18n } from '../i18n/useI18n';

type Translate = ReturnType<typeof useI18n>['t'];
type FormatNumber = ReturnType<typeof useI18n>['formatNumber'];

/**
 * What was received of an image that is not complete, in words (task 094): "N of M segments" with the
 * real counts, only the received count when the expected one is not known, and a statement that the
 * count is not available when neither is. Never a percentage. `null` for a product that is complete
 * or whose status is unknown, and for one the server gave no counts for.
 */
export function completenessText(
  t: Translate,
  formatNumber: FormatNumber,
  status: ProductStatus,
  completeness: ProductCompleteness | undefined,
): string | null {
  if ((status !== 'incomplete' && status !== 'in_progress') || completeness === undefined) return null;
  const { segmentsReceived: received, segmentsExpected: expected } = completeness;
  if (received !== null && expected !== null) {
    return t('viewer.completeness.segments', { received: formatNumber(received), expected: formatNumber(expected) });
  }
  if (received !== null) return t('viewer.completeness.received', { received: formatNumber(received) });
  return t('viewer.completeness.unknown');
}

/**
 * The reasons an image is incomplete that the product states, as catalog keys: what is missing (from
 * the lists it carries) and how reception of the image ended. A reason the product does not state is
 * not guessed; with none, the caller says it is not known.
 */
export function reasonKeys(coverage: ProductCoverage): readonly TranslationKey[] {
  const keys: TranslationKey[] = [];
  if (coverage.missingSegments.length > 0) keys.push('viewer.why.segmentsMissing');
  else if (coverage.missingRegions.some((region) => region.kind === 'missing')) keys.push('viewer.why.linesMissing');
  if (coverage.missingRegions.some((region) => region.kind === 'recovered-fill')) keys.push('viewer.why.linesLost');
  const ended: Readonly<Record<string, TranslationKey>> = {
    superseded: 'viewer.why.superseded',
    timeout: 'viewer.why.timeout',
    evicted: 'viewer.why.evicted',
    'end-of-stream': 'viewer.why.end-of-stream',
  };
  const closing = coverage.closedBy === null ? undefined : ended[coverage.closedBy];
  if (closing !== undefined) keys.push(closing);
  return keys;
}
