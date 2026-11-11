// SPDX-License-Identifier: GPL-3.0-or-later

import type { SatelliteStatus } from '../../api/types';
import { Badge, type Tone } from '../../components/Badge';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

const TONES: Record<SatelliteStatus, Tone | undefined> = {
  transmitting: 'success',
  standby: 'attention',
  'not-transmitting': 'attention',
  decommissioned: undefined,
};

/** The operational status of a satellite. The text always says it; the color only repeats it. */
export function StatusBadge({ status }: { readonly status: SatelliteStatus }) {
  const { t } = useI18n();
  return <Badge tone={TONES[status]}>{t(`satellites.status.${status}` as TranslationKey)}</Badge>;
}
