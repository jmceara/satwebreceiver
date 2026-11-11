// SPDX-License-Identifier: GPL-3.0-or-later

import { presentApiError } from '../api/present';
import { useI18n } from '../i18n/useI18n';
import { Alert } from './Alert';
import { Button } from './Button';

interface ErrorBlockProps {
  /** What the request threw. */
  readonly error: unknown;
  /** Runs the request again; without it no retry button is shown. */
  readonly onRetry?: (() => void) | undefined;
}

/**
 * Error of a data area: a translated message, the request identifier (to find the log entry) and a
 * retry action. No internal detail is shown.
 */
export function ErrorBlock({ error, onRetry }: ErrorBlockProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const presented = presentApiError(error, i18n);
  return (
    <Alert tone="error" title={t('errorBlock.title')}>
      <p className="error-block-message">{presented.message}</p>
      {presented.requestId !== null && (
        <p className="error-block-request">{t('errorBlock.requestId', { id: presented.requestId })}</p>
      )}
      {onRetry !== undefined && (
        <Button size="small" onClick={onRetry}>
          {t('errorBlock.retry')}
        </Button>
      )}
    </Alert>
  );
}
