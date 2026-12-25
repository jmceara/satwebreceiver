// SPDX-License-Identifier: GPL-3.0-or-later

import { useI18n } from '../../../i18n/useI18n';

const SECONDS_PER_DAY = 86_400;

/** The time the station has been up, as the General block writes it. */
export function useUptimeText(): (seconds: number) => string {
  const { t } = useI18n();
  return (seconds) => {
    const days = Math.floor(seconds / SECONDS_PER_DAY);
    const rest = seconds % SECONDS_PER_DAY;
    const clock = [Math.floor(rest / 3600), Math.floor((rest % 3600) / 60), rest % 60].map((part) => String(part).padStart(2, '0')).join(':');
    return days > 0 ? t('dashboard.uptimeWithDays', { days, time: clock }) : clock;
  };
}
