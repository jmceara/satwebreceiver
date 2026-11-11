// SPDX-License-Identifier: GPL-3.0-or-later

import type { TranslationKey } from '../i18n/catalog';
import type { Translator } from '../i18n/translate';
import { isApiClientError } from './errors';
import type { FieldProblem, StateReason } from './types';

/**
 * Presentation of API errors (docs/frontend/components.md#error-presentation). The operator sees a
 * translated sentence and the request identifier, never the cause, the stack, the status line or
 * the text of an exception.
 */

/** The part of the translator the presentation needs. */
export type ErrorTranslator = Pick<Translator, 't' | 'has'>;

export interface PresentedError {
  /** Translated sentence for the whole request. */
  readonly message: string;
  /** Identifier to look up in the log; `null` when the backend sent none (network failure, timeout). */
  readonly requestId: string | null;
  /** Translated problem per field, for fields the form shows next to the control. */
  readonly fields: Readonly<Record<string, string>>;
}

/**
 * Text for an error or reason code. Order: the text of the code (`errors.<code>`), then the text of
 * the error class (`errorClasses.<class>`), then the English message sent by the backend (only when
 * it is a safe backend message and no key exists), then the generic text.
 */
function textFor(
  translator: ErrorTranslator,
  code: string,
  errorClass: string | null,
  serverMessage: string | null,
): string {
  const byCode = `errors.${code}`;
  if (translator.has(byCode)) return translator.t(byCode as TranslationKey);
  if (errorClass !== null) {
    const byClass = `errorClasses.${errorClass}`;
    if (translator.has(byClass)) return translator.t(byClass as TranslationKey);
  }
  if (serverMessage !== null && serverMessage.trim() !== '') return serverMessage;
  return translator.t('errors.unknown');
}

function presentFields(
  translator: ErrorTranslator,
  fields: readonly FieldProblem[],
): Readonly<Record<string, string>> {
  const result: Record<string, string> = {};
  for (const problem of fields) {
    // The first problem of a field is the one shown; the others would repeat the same advice.
    result[problem.field] ??= textFor(translator, problem.code, null, problem.message);
  }
  return result;
}

/**
 * Turns anything thrown by a request into what the screen shows. An error that is not an
 * `ApiClientError` is a programming error: it gets the generic text and nothing else.
 */
export function presentApiError(error: unknown, translator: ErrorTranslator): PresentedError {
  if (!isApiClientError(error)) {
    return { message: translator.t('errors.unknown'), requestId: null, fields: {} };
  }
  // The messages of the client's own errors are English developer text: only their keys are shown.
  const serverMessage = error.kind === 'api' ? error.message : null;
  return {
    message: textFor(translator, error.code, error.errorClass, serverMessage),
    requestId: error.requestId,
    fields: presentFields(translator, error.fields),
  };
}

/** Text of the reason of a `Warning` or `Error` state: translated by code, else the backend text. */
export function presentStateReason(reason: StateReason, translator: ErrorTranslator): string {
  return textFor(translator, reason.code, null, reason.message);
}
