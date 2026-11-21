// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';

import { onRateLimited } from '../api/rateLimitEvents';
import { Alert } from '../components/Alert';
import { useI18n } from '../i18n/useI18n';

/**
 * The notice shown while the server refuses requests of this browser for their rate (task 121):
 * how long until reads are tried again. Several refusals in a row extend the one notice instead
 * of adding more; it goes away when the wait is over.
 */
export function RateLimitNotice({ now = Date.now }: { readonly now?: () => number }) {
  const { t } = useI18n();
  const [until, setUntil] = useState<number | null>(null);
  const [, setTick] = useState(0);

  useEffect(
    () =>
      onRateLimited((seconds) => {
        const end = now() + Math.max(seconds, 1) * 1000;
        setUntil((previous) => (previous === null || end > previous ? end : previous));
      }),
    [now],
  );

  useEffect(() => {
    if (until === null) return undefined;
    const timer = setInterval(() => {
      if (now() >= until) setUntil(null);
      else setTick((tick) => tick + 1);
    }, 1000);
    return () => {
      clearInterval(timer);
    };
  }, [until, now]);

  if (until === null) return null;
  const count = Math.max(1, Math.ceil((until - now()) / 1000));
  return (
    <div className="rate-limit-notice">
      <Alert tone="attention" title={t('layout.rateLimitNotice.title')}>
        <p>{t('layout.rateLimitNotice.text', { count })}</p>
      </Alert>
    </div>
  );
}
