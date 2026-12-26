// SPDX-License-Identifier: GPL-3.0-or-later

import { serverClock } from '../../i18n/serverClock';
import { useI18n } from '../../i18n/useI18n';
import { clockOf } from '../../modules/dashboard/widgets/imageText';

/** `17:00 UTC · 14:00 GMT-3`: when a picture was taken, in UTC and in the clock of the station. */
export function PictureClock({ time, className }: { readonly time: string; readonly className: string }) {
  const { language } = useI18n();
  const server = serverClock(language, time);
  return (
    <p className={className}>
      <time dateTime={time}>{`${clockOf(time)} UTC${server === null ? '' : ` · ${server}`}`}</time>
    </p>
  );
}
