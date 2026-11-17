// SPDX-License-Identifier: GPL-3.0-or-later

import { type ReactNode, useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { PluginMetadata, PluginParameter, PluginParameterKind, PluginPipeline } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { PluginReasons, PluginStateBadge } from './PluginState';

export type PluginDetailApi = Pick<ApiClient, 'getPlugin'>;

function Fact({ label, children }: { readonly label: string; readonly children: ReactNode }) {
  return (
    <div className="plugin-fact">
      <dt>{label}</dt>
      <dd>{children}</dd>
    </div>
  );
}

/** A list of identifiers, or the text that says it is empty. */
function Identifiers({ items, empty }: { readonly items: readonly string[]; readonly empty: string }) {
  if (items.length === 0) return <span className="plugin-muted">{empty}</span>;
  return (
    <ul className="plugin-tags">
      {items.map((item) => (
        <li key={item}>
          <code>{item}</code>
        </li>
      ))}
    </ul>
  );
}

function useKindText(): (kind: PluginParameterKind) => string {
  const { t, formatNumber } = useI18n();
  return (kind) => {
    switch (kind.type) {
      case 'integer':
        return t('plugins.kind.integer', { min: formatNumber(kind.min), max: formatNumber(kind.max), step: formatNumber(kind.step) });
      case 'float':
        return t('plugins.kind.float', { min: formatNumber(kind.min), max: formatNumber(kind.max) });
      case 'boolean':
        return t('plugins.kind.boolean');
      case 'enumeration':
        return t('plugins.kind.enumeration', { choices: kind.choices.join(', ') });
      case 'text':
        return t('plugins.kind.text', { max: formatNumber(kind.maxLen) });
    }
  };
}

function Parameters({ parameters }: { readonly parameters: readonly PluginParameter[] }) {
  const { t, formatNumber } = useI18n();
  const kindText = useKindText();
  if (parameters.length === 0) return <p className="plugin-muted">{t('plugins.noParameters')}</p>;
  const value = (parameter: PluginParameter) => {
    if (typeof parameter.default === 'boolean') return parameter.default ? t('plugins.on') : t('plugins.off');
    return typeof parameter.default === 'number' ? formatNumber(parameter.default) : parameter.default;
  };
  return (
    <div className="plugin-table-wrap" tabIndex={0}>
      <table className="plugin-table">
        <thead>
          <tr>
            <th scope="col">{t('plugins.parameterKey')}</th>
            <th scope="col">{t('plugins.parameterKind')}</th>
            <th scope="col">{t('plugins.parameterUnit')}</th>
            <th scope="col">{t('plugins.parameterDefault')}</th>
            <th scope="col">{t('plugins.parameterChange')}</th>
          </tr>
        </thead>
        <tbody>
          {parameters.map((parameter) => (
            <tr key={parameter.key}>
              <th scope="row">
                <code>{parameter.key}</code>
              </th>
              <td>{kindText(parameter.kind)}</td>
              <td>{parameter.unit ?? t('plugins.noUnit')}</td>
              <td className="plugin-mono">{value(parameter)}</td>
              <td>{parameter.live ? t('plugins.live') : t('plugins.restart')}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function Pipeline({ pipeline }: { readonly pipeline: PluginPipeline }) {
  const { t, formatNumber } = useI18n();
  return (
    <section className="plugin-pipeline" aria-label={t('plugins.pipelineLabel', { name: pipeline.name })}>
      <h4>
        {pipeline.name} <code>{pipeline.id}</code> <span className="plugin-mono">{pipeline.version}</span>
      </h4>
      <ol className="plugin-stages">
        {pipeline.stages.map((stage) => (
          <li key={stage.id}>
            <code>{stage.id}</code> <span className="plugin-muted">{stage.kind}</span>{' '}
            <span>
              {stage.inputs.map((port) => port.kind).join(', ') || '—'} → {stage.outputs.map((port) => port.kind).join(', ') || '—'}
            </span>
          </li>
        ))}
      </ol>
      <ul className="plugin-links" aria-label={t('plugins.linksLabel')}>
        {pipeline.links.map((link) => (
          <li key={`${link.from}-${link.to}`}>
            <code>{link.from}</code> → <code>{link.to}</code>{' '}
            <span className="plugin-muted">
              {link.capacityClass !== null
                ? t('plugins.capacityClass', { name: link.capacityClass })
                : t('plugins.capacityFixed', { count: formatNumber(link.capacityFixed ?? 0) })}
            </span>
          </li>
        ))}
      </ul>
    </section>
  );
}

function Metadata({ metadata }: { readonly metadata: PluginMetadata }) {
  const { t, formatNumber } = useI18n();
  const hardware = metadata.hardwareRequirements;
  const compatibility = metadata.compatibility;
  const mega = (value: number) => formatNumber(value / 1_000_000, { maximumFractionDigits: 3 });
  return (
    <>
      <p>{metadata.description}</p>
      <dl className="plugin-facts">
        <Fact label={t('plugins.version')}>
          <span className="plugin-mono">{metadata.version}</span>
        </Fact>
        <Fact label={t('plugins.protocol')}>
          <code>{metadata.protocol}</code>
        </Fact>
        <Fact label={t('plugins.satellites')}>
          <Identifiers items={metadata.supportedSatellites} empty={t('plugins.noSatellites')} />
        </Fact>
        <Fact label={t('plugins.capabilities')}>
          <Identifiers items={metadata.capabilities} empty={t('plugins.noneDeclared')} />
        </Fact>
        <Fact label={t('plugins.outputFormats')}>
          <Identifiers items={metadata.outputFormats} empty={t('plugins.noneDeclared')} />
        </Fact>
        <Fact label={t('plugins.hardware')}>
          <span>{t('plugins.minSampleRate', { value: mega(hardware.minSampleRate) })}</span>
          <span>{t('plugins.minBandwidth', { value: mega(hardware.minBandwidthHz) })}</span>
          <span>
            {hardware.platforms.length === 0
              ? t('plugins.anyPlatform')
              : t('plugins.platforms', { platforms: hardware.platforms.join(', ') })}
          </span>
        </Fact>
        <Fact label={t('plugins.dependencies')}>
          {metadata.dependencies.length === 0 ? (
            <span className="plugin-muted">{t('plugins.noDependencies')}</span>
          ) : (
            <ul className="plugin-tags">
              {metadata.dependencies.map((dependency) => (
                <li key={dependency.plugin}>
                  <code>{dependency.plugin}</code>{' '}
                  <span className="plugin-mono">≥ {dependency.minVersion}</span>
                </li>
              ))}
            </ul>
          )}
        </Fact>
        <Fact label={t('plugins.compatibility')}>
          <span>
            {t('plugins.contracts')}{' '}
            <span className="plugin-mono">
              {t('plugins.contractValues', {
                plugin: compatibility.pluginContract,
                pipeline: compatibility.pipelineContract,
                stage: compatibility.stageContract,
              })}
            </span>
          </span>
          <span>
            {compatibility.validatedPlatforms.length === 0
              ? t('plugins.notValidated')
              : t('plugins.validatedOn', { platforms: compatibility.validatedPlatforms.join(', ') })}
          </span>
        </Fact>
      </dl>
      <h3 className="plugin-subtitle">{t('plugins.parameters')}</h3>
      <Parameters parameters={metadata.configurationParameters} />
      <h3 className="plugin-subtitle">{t('plugins.pipelines')}</h3>
      {metadata.availablePipelines.length === 0 ? (
        <p className="plugin-muted">{t('plugins.noPipelines')}</p>
      ) : (
        metadata.availablePipelines.map((pipeline) => <Pipeline key={pipeline.id} pipeline={pipeline} />)
      )}
    </>
  );
}

/** One plugin in full, read from the server: its state, its reasons and its 13 fields. */
export function PluginDetailCard({ api, id }: { readonly api: PluginDetailApi; readonly id: string }) {
  const { t } = useI18n();
  const load = useCallback((signal: AbortSignal) => api.getPlugin(id, { signal }), [api, id]);
  const detail = useRequest(load);
  if (detail.data === null || detail.data.id !== id) {
    return (
      <Card>
        <CardBody>
          {detail.status === 'error' ? <ErrorBlock error={detail.error} onRetry={detail.reload} /> : <LoadingIndicator />}
        </CardBody>
      </Card>
    );
  }
  const plugin = detail.data;
  return (
    <Card>
      <CardHeader
        title={t('plugins.detailTitle', { name: plugin.name ?? id })}
        subtitle={<code>{id}</code>}
        actions={<PluginStateBadge state={plugin.state} reasons={plugin.reasons} />}
      />
      <CardBody>
        <PluginReasons reasons={plugin.reasons} />
        {plugin.metadata === null ? (
          <p>{t('plugins.metadataRefused')}</p>
        ) : (
          <Metadata metadata={plugin.metadata} />
        )}
      </CardBody>
    </Card>
  );
}
