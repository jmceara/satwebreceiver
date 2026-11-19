// SPDX-License-Identifier: GPL-3.0-or-later

import type { AnimationCapabilities } from '../../api/types';
import type { Translator } from '../../i18n/translate';

/** What the format field says about MP4: that it is encoded and by what, or that it is not available and why. */
export function mp4Help(t: Translator['t'], mp4: AnimationCapabilities['mp4']): string {
  if (mp4.state !== 'available') {
    return `${t('imageAnimation.export.mp4Unsupported')} ${mp4.reason ?? t('imageAnimation.export.mp4NoReason')}`;
  }
  return mp4.encoder !== null
    ? t('imageAnimation.export.mp4Encoder', { encoder: mp4.encoder })
    : t('imageAnimation.export.mp4Available');
}
