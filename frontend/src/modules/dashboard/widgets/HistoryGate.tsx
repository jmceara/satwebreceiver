// SPDX-License-Identifier: GPL-3.0-or-later

import { History } from 'lucide-react';
import type { ReactNode } from 'react';

import { ErrorBlock } from '../../../components/ErrorBlock';
import { EmptyState } from '../../../components/EmptyState';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { useI18n } from '../../../i18n/useI18n';
import { StandardState } from '../../../shared/widgets/WidgetBody';
import { usePageData, type SeriesCatalogue } from '../data/PageData';

export type ReadyCatalogue = Extract<SeriesCatalogue, { readonly status: 'ready' }>;

/**
 * What every history widget shows until the station can answer: loading, the standard *Not Implemented* state of a station
 * without a history store, the empty state of a history that is switched off, or the error with *Try again*.
 */
export function HistoryGate({ children }: { readonly children: (catalogue: ReadyCatalogue) => ReactNode }) {
  const { t } = useI18n();
  const { catalogue } = usePageData();
  switch (catalogue.status) {
    case 'loading':
      return <LoadingIndicator />;
    case 'notImplemented':
      return <StandardState state="notImplemented" />;
    case 'disabled':
      return (
        <EmptyState icon={History} title={t('charts.disabled.title')}>
          {t('charts.disabled.text')}
        </EmptyState>
      );
    case 'error':
      return <ErrorBlock error={catalogue.error} onRetry={catalogue.reload} />;
    case 'ready':
      return <>{children(catalogue)}</>;
  }
}
