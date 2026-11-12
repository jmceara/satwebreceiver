// SPDX-License-Identifier: GPL-3.0-or-later

import { isApiClientError } from '../../api/errors';
import { presentApiError } from '../../api/present';
import type { PipelineLastError } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import type { I18n } from '../../i18n/context';

/** Code of the refusal that names the instance that owns the source. */
const SOURCE_IN_USE = 'pipeline.source_in_use';

/**
 * Translated sentence for a failed command or parameter change. The refusal for a source in use
 * also carries the server text, because only it names the instance that owns the source; any other
 * code goes through the standard error presentation.
 */
export function presentPipelineError(error: unknown, i18n: I18n): string {
  if (isApiClientError(error) && error.kind === 'api' && error.code === SOURCE_IN_USE) {
    return i18n.t('pipelines.sourceInUse', { message: error.message });
  }
  return presentApiError(error, i18n).message;
}

/** Translated summary of the last error of an instance; the technical text when its code is not known. */
export function lastErrorSummary(error: PipelineLastError, i18n: I18n): string {
  const key = `errors.${error.code}`;
  return i18n.has(key) ? i18n.t(key as TranslationKey) : error.message;
}
