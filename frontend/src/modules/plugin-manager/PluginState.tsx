// SPDX-License-Identifier: GPL-3.0-or-later

import type { PluginReason, PluginStateName } from '../../api/types';
import { StateBadge } from '../../components/StateBadge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/** Translated summary of a reason code; the backend's technical text when the code is not known. */
export function useReasonText(): (reason: PluginReason) => string {
  const { t, has } = useI18n();
  return (reason) => {
    const key = `plugins.reason.${reason.code.replace(/^plugin\./u, '')}`;
    return has(key) ? t(key as TranslationKey) : reason.message;
  };
}

/**
 * The state of a plugin with the standard state badge: the text is the exact state name, and an
 * `Error` shows its first reason.
 */
export function PluginStateBadge({
  state,
  reasons,
}: {
  readonly state: PluginStateName;
  readonly reasons: readonly PluginReason[];
}) {
  const reasonText = useReasonText();
  const first = reasons[0];
  switch (state) {
    case 'available':
      return <StateBadge state="Available" />;
    case 'running':
      return <StateBadge state="Running" />;
    case 'unsupported':
      return <StateBadge state="Unsupported" />;
    case 'error':
      return <StateBadge state="Error" reason={first === undefined ? '' : reasonText(first)} />;
  }
}

/** Every reason: the translated summary, the field and the technical text (in English). */
export function PluginReasons({ reasons }: { readonly reasons: readonly PluginReason[] }) {
  const { t } = useI18n();
  const reasonText = useReasonText();
  if (reasons.length === 0) return null;
  return (
    <ul className="plugin-reasons" aria-label={t('plugins.reasonsLabel')}>
      {reasons.map((reason, index) => (
        <li key={`${reason.code}-${String(index)}`}>
          <span>{reasonText(reason)}</span>{' '}
          <span className="plugin-field">{t('plugins.field', { field: reason.field })}</span>
          <code className="plugin-technical">{reason.message}</code>
        </li>
      ))}
    </ul>
  );
}
