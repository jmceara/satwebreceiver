// SPDX-License-Identifier: GPL-3.0-or-later

import type { TranslationKey } from '../../i18n/catalog';
import type { Translator } from '../../i18n/translate';

/** The codes the interface has a translated text for (`ISSUE_CODES` of `swr-config`). */
const CODES: Readonly<Record<string, TranslationKey>> = {
  'config.malformed_json': 'configIssue.malformedJson',
  'config.document_too_large': 'configIssue.documentTooLarge',
  'config.invalid_type': 'configIssue.invalidType',
  'config.unknown_key': 'configIssue.unknownKey',
  'config.unsupported_version': 'configIssue.unsupportedVersion',
  'config.out_of_range': 'configIssue.outOfRange',
  'config.not_allowed_value': 'configIssue.notAllowedValue',
  'config.too_long': 'configIssue.tooLong',
  'config.too_many_items': 'configIssue.tooManyItems',
  'config.invalid_format': 'configIssue.invalidFormat',
  'config.path_traversal': 'configIssue.pathTraversal',
  'config.path_not_normalized': 'configIssue.pathNotNormalized',
  'config.path_not_absolute': 'configIssue.pathNotAbsolute',
  'config.path_forbidden': 'configIssue.pathForbidden',
  'config.remote_requires_opt_in': 'configIssue.remoteRequiresOptIn',
  'config.no_client_networks': 'configIssue.noClientNetworks',
  'config.threshold_order': 'configIssue.thresholdOrder',
  'config.duplicate_entry': 'configIssue.duplicateEntry',
  'config.unknown_reference': 'configIssue.unknownReference',
  'config.not_power_of_two': 'configIssue.notPowerOfTwo',
  'config.not_implemented': 'configIssue.notImplemented',
  'config.required': 'configIssue.required',
  'config.retention_conflict': 'configIssue.retentionConflict',
  'config.retention_enable_requires_preview': 'configIssue.retentionEnableRequiresPreview',
};

/** Whether the interface can translate the code. */
export function isKnownIssueCode(code: string): boolean {
  return code in CODES;
}

/**
 * The translated message of a problem. The values the message mentions (limits, accepted values)
 * come from the parameters of the rule; the offending value is never part of it.
 */
export function issueMessage(
  issue: { readonly code: string; readonly params?: Readonly<Record<string, unknown>> | undefined },
  t: Translator['t'],
  fallback?: string,
): string {
  const key = CODES[issue.code];
  if (key === undefined) return fallback ?? t('configIssue.generic');
  const values: Record<string, string | number> = {};
  for (const [name, value] of Object.entries(issue.params ?? {})) {
    if (typeof value === 'number' || typeof value === 'string') values[name] = value;
    else if (Array.isArray(value)) values[name] = value.map(String).join(', ');
  }
  return t(key, values);
}
