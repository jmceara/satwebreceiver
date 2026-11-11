// SPDX-License-Identifier: GPL-3.0-or-later

import { LoaderCircle } from 'lucide-react';
import { useEffect, useState } from 'react';

import { useI18n } from '../i18n/useI18n';
import { Icon } from './Icon';

/**
 * Time a request must take before the loading indicator appears, in milliseconds. A response that
 * arrives sooner shows no flicker. Single value for every screen.
 */
export const LOADING_DELAY_MS = 300;

/**
 * Loading indicator for a content area. The area keeps its size from the first moment (the wrapper
 * has a minimum height); the spinner and its text appear only after `LOADING_DELAY_MS`.
 */
export function LoadingIndicator({ delayMs = LOADING_DELAY_MS }: { readonly delayMs?: number }) {
  const { t } = useI18n();
  const [visible, setVisible] = useState(false);

  useEffect(() => {
    const timer = window.setTimeout(() => {
      setVisible(true);
    }, delayMs);
    return () => {
      window.clearTimeout(timer);
    };
  }, [delayMs]);

  return (
    <div className="loading-area" role="status" aria-busy="true">
      {visible && (
        <>
          <span className="spinner">
            <Icon icon={LoaderCircle} />
          </span>
          <span>{t('loading.label')}</span>
        </>
      )}
    </div>
  );
}
