// SPDX-License-Identifier: GPL-3.0-or-later

import { Puzzle } from 'lucide-react';
import { useCallback, useState } from 'react';

import { api as applicationApi } from '../../api';
import type { ApiClient } from '../../api/client';
import type { PluginSummary } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { PluginDetailCard } from './PluginDetailCard';
import { PluginReasons, PluginStateBadge } from './PluginState';

export type PluginApi = Pick<ApiClient, 'getPlugins' | 'getPlugin'>;

function ItemContent({ plugin }: { readonly plugin: PluginSummary }) {
  const { t } = useI18n();
  return (
    <>
      <span className="plugin-item-name">{plugin.name ?? t('plugins.unnamed')}</span>
      <span className="plugin-item-facts">
        {plugin.protocol ?? t('plugins.unknownProtocol')} ·{' '}
        <span className="plugin-mono">{plugin.version ?? t('plugins.unknownVersion')}</span>
      </span>
      <PluginStateBadge state={plugin.state} reasons={plugin.reasons} />
    </>
  );
}

/**
 * The Plugin Manager: exactly the plugins the server registered, valid or not, with their state;
 * the detail of one plugin shows its 13 fields, its pipelines and its parameters. Nothing is
 * listed for demonstration: with no plugin it says so.
 */
export function PluginManagerPage({ api = applicationApi }: { readonly api?: PluginApi }) {
  const { t } = useI18n();
  const load = useCallback((signal: AbortSignal) => api.getPlugins({ signal }), [api]);
  const list = useRequest(load);
  const [openId, setOpenId] = useState<string | null>(null);

  const header = <PageHeader title={t('modules.pluginManager')} subtitle={t('plugins.intro')} />;
  if (list.data === null) {
    return (
      <>
        {header}
        {list.status === 'error' ? <ErrorBlock error={list.error} onRetry={list.reload} /> : <LoadingIndicator />}
      </>
    );
  }

  const { plugins, contract } = list.data;
  const shownId = openId ?? plugins.find((plugin) => plugin.id !== null)?.id ?? null;

  return (
    <>
      {header}
      <div className="plugin-layout">
        {plugins.length === 0 ? (
          <Card>
            <CardBody>
              <EmptyState icon={Puzzle} title={t('plugins.emptyTitle')}>
                {t('plugins.emptyText')}
              </EmptyState>
            </CardBody>
          </Card>
        ) : (
          <>
            <Card>
              <CardHeader title={t('plugins.listTitle')} subtitle={t('plugins.contract', { version: contract })} />
              <CardBody>
                <ul className="plugin-list" aria-label={t('plugins.listLabel')}>
                  {plugins.map((plugin) => (
                    <li key={plugin.position}>
                      {plugin.id === null ? (
                        <div className="plugin-item">
                          <ItemContent plugin={plugin} />
                        </div>
                      ) : (
                        <button
                          type="button"
                          className="plugin-item"
                          aria-pressed={plugin.id === shownId}
                          aria-label={t('plugins.open', { name: plugin.name ?? plugin.id })}
                          onClick={() => {
                            setOpenId(plugin.id);
                          }}
                        >
                          <ItemContent plugin={plugin} />
                        </button>
                      )}
                      {plugin.id === null && <PluginReasons reasons={plugin.reasons} />}
                    </li>
                  ))}
                </ul>
              </CardBody>
            </Card>
            {shownId !== null && <PluginDetailCard key={shownId} api={api} id={shownId} />}
          </>
        )}
      </div>
    </>
  );
}
