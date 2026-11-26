// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';
import { useParams } from 'react-router';

import { api as applicationApi } from '../../api';
import type { ApiClient } from '../../api/client';
import type { PluginDetail } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { CollectionScreen } from '../../shared/collection';
import { pluginDescription, pluginItemId } from './pluginDescription';
import { useReasonText } from './PluginState';

export type PluginApi = Pick<ApiClient, 'getPlugins' | 'getPlugin'>;

/**
 * The Plugin Manager (task 164, a collection screen since task 325): exactly the plugins the server
 * registered, valid or not, with their state; the chosen one (`/plugin-manager/<plugin>/<section>`)
 * shows its 13 fields in the sections Overview, Capabilities, Settings and Pipeline. Nothing is
 * listed for demonstration: with no plugin it says so.
 */
export function PluginManagerPage({ api = applicationApi }: { readonly api?: PluginApi }) {
  const { t, formatNumber } = useI18n();
  const reasonText = useReasonText();
  const params = useParams<{ item?: string }>();
  const load = useCallback((signal: AbortSignal) => api.getPlugins({ signal }), [api]);
  const list = useRequest(load);

  const plugins = list.data?.plugins ?? [];
  const chosen = params.item === undefined ? plugins[0] : plugins.find((plugin) => pluginItemId(plugin) === params.item);
  const chosenId = chosen?.id ?? null;
  const loadDetail = useCallback(
    (signal: AbortSignal): Promise<PluginDetail | null> =>
      chosenId === null ? Promise.resolve(null) : api.getPlugin(chosenId, { signal }),
    [api, chosenId],
  );
  const detail = useRequest(loadDetail);

  if (list.data === null) {
    return (
      <>
        <PageHeader title={t('modules.pluginManager')} subtitle={t('plugins.intro')} />
        {list.status === 'error' ? <ErrorBlock error={list.error} onRetry={list.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const pending =
    detail.status === 'error' ? <ErrorBlock error={detail.error} onRetry={detail.reload} /> : <LoadingIndicator />;
  const description = pluginDescription(
    { list: list.data, detail: { id: chosenId, data: detail.data, pending } },
    { t, formatNumber, reasonText },
  );
  return <CollectionScreen description={description} />;
}
