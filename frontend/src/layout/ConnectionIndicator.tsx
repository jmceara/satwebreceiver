// SPDX-License-Identifier: GPL-3.0-or-later

import { LoaderCircle, Wifi, WifiOff, type LucideIcon } from 'lucide-react';

import { useConnection, type ConnectionStatus } from '../api/connection';
import { Icon } from '../components/Icon';
import { cx } from '../components/cx';
import { useI18n } from '../i18n/useI18n';

const ICONS: Record<ConnectionStatus, LucideIcon> = {
  connected: Wifi,
  reconnecting: LoaderCircle,
  disconnected: WifiOff,
};

/**
 * Connection status in the top bar: icon and text for connected, reconnecting and disconnected.
 * While the values are stale it adds the sentence that explains why they are marked outdated.
 */
export function ConnectionIndicator() {
  const { t } = useI18n();
  const { status, stale } = useConnection();
  return (
    <div
      className={cx('connection', status)}
      role="status"
      aria-label={t('connection.label')}
      title={stale ? t('connection.staleNote') : t('connection.label')}
    >
      <Icon icon={ICONS[status]} />
      <span className="connection-text">{t(`connection.${status}`)}</span>
    </div>
  );
}
