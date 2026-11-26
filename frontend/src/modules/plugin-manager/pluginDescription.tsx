// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import type { PluginDetail, PluginList, PluginMetadata, PluginParameter, PluginParameterKind, PluginReason, PluginStateName, PluginSummary } from '../../api/types';
import type { TranslationKey } from '../../i18n/catalog';
import type { CollectionItem, FactRow, ItemSection, ItemState, ScreenDescription, SectionBlock } from '../../shared/collection';

/** The translation functions the description needs, from `useI18n`. */
export interface PluginTexts {
  readonly t: (key: TranslationKey, values?: Readonly<Record<string, string | number>>) => string;
  readonly formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string;
  readonly reasonText: (reason: PluginReason) => string;
}

/** The route id of a plugin: its identifier, or its position for a plugin refused without one. */
export function pluginItemId(plugin: PluginSummary): string {
  return plugin.id ?? `unnamed-${String(plugin.position)}`;
}

function stateOf(state: PluginStateName, reasons: readonly PluginReason[], text: PluginTexts): ItemState {
  switch (state) {
    case 'available':
      return { name: 'Available' };
    case 'running':
      return { name: 'Running' };
    case 'unsupported':
      return { name: 'Unsupported' };
    case 'error':
      return { name: 'Error', reason: reasons[0] === undefined ? '' : text.reasonText(reasons[0]) };
  }
}

function kindText(kind: PluginParameterKind, { t, formatNumber }: PluginTexts): string {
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
}

function Lines({ lines }: { readonly lines: readonly ReactNode[] }) {
  return (
    <span className="detail-lines">
      {lines.map((line, index) => (
        <span key={index}>{line}</span>
      ))}
    </span>
  );
}

/** The reasons of a refused or unusable plugin: the translated summary, the field and the technical text. */
function reasonsBlock(reasons: readonly PluginReason[], text: PluginTexts): SectionBlock[] {
  if (reasons.length === 0) return [];
  return [
    {
      kind: 'facts',
      heading: text.t('plugins.reasonsLabel'),
      rows: reasons.map((reason, index) => ({
        id: `reason-${String(index)}`,
        label: text.reasonText(reason),
        value: <code className="plugin-technical">{reason.message}</code>,
        note: text.t('plugins.field', { field: reason.field }),
      })),
    },
  ];
}

function overviewFacts(id: string, metadata: PluginMetadata, text: PluginTexts): FactRow[] {
  const { t, formatNumber } = text;
  const mega = (value: number) => formatNumber(value / 1_000_000, { maximumFractionDigits: 3 });
  const hardware = metadata.hardwareRequirements;
  const compatibility = metadata.compatibility;
  return [
    { id: 'id', label: t('plugins.identifier'), value: id, mono: true },
    { id: 'version', label: t('plugins.version'), value: metadata.version, mono: true },
    { id: 'protocol', label: t('plugins.protocol'), value: metadata.protocol, mono: true },
    {
      id: 'hardware',
      label: t('plugins.hardware'),
      value: (
        <Lines
          lines={[
            t('plugins.minSampleRate', { value: mega(hardware.minSampleRate) }),
            t('plugins.minBandwidth', { value: mega(hardware.minBandwidthHz) }),
            hardware.platforms.length === 0 ? t('plugins.anyPlatform') : t('plugins.platforms', { platforms: hardware.platforms.join(', ') }),
          ]}
        />
      ),
    },
    {
      id: 'dependencies',
      label: t('plugins.dependencies'),
      value:
        metadata.dependencies.length === 0 ? (
          t('plugins.noDependencies')
        ) : (
          <Lines
            lines={metadata.dependencies.map((dependency) => (
              <>
                <code>{dependency.plugin}</code> <span className="mono">≥ {dependency.minVersion}</span>
              </>
            ))}
          />
        ),
    },
    {
      id: 'compatibility',
      label: t('plugins.compatibility'),
      value: (
        <Lines
          lines={[
            <>
              {t('plugins.contracts')}{' '}
              <span className="mono">
                {t('plugins.contractValues', {
                  plugin: compatibility.pluginContract,
                  pipeline: compatibility.pipelineContract,
                  stage: compatibility.stageContract,
                })}
              </span>
            </>,
            compatibility.validatedPlatforms.length === 0
              ? t('plugins.notValidated')
              : t('plugins.validatedOn', { platforms: compatibility.validatedPlatforms.join(', ') }),
          ]}
        />
      ),
    },
  ];
}

function parameterRow(parameter: PluginParameter, text: PluginTexts): FactRow {
  const { t, formatNumber } = text;
  const value =
    typeof parameter.default === 'boolean'
      ? parameter.default
        ? t('plugins.on')
        : t('plugins.off')
      : typeof parameter.default === 'number'
        ? formatNumber(parameter.default)
        : parameter.default;
  return {
    id: parameter.key,
    label: parameter.key,
    value,
    mono: true,
    unit: parameter.unit ?? undefined,
    note: `${kindText(parameter.kind, text)} · ${parameter.live ? t('plugins.live') : t('plugins.restart')}`,
  };
}

/** The four sections of a plugin whose metadata was accepted. */
function sectionsOf(detail: PluginDetail, metadata: PluginMetadata, text: PluginTexts): ItemSection[] {
  const { t, formatNumber } = text;
  const identifiers = (items: readonly string[]) => items.map((label) => ({ label }));
  const pipelineBlocks: SectionBlock[] =
    metadata.availablePipelines.length === 0
      ? [{ kind: 'text', text: t('plugins.noPipelines') }]
      : metadata.availablePipelines.flatMap((pipeline): SectionBlock[] => [
          {
            kind: 'stages',
            heading: t('plugins.pipelineHeading', { name: pipeline.name, id: pipeline.id, version: pipeline.version }),
            stages: pipeline.stages.map((stage) => ({
              id: stage.id,
              name: stage.id,
              kind: stage.kind,
              types: `${stage.inputs.map((port) => port.kind).join(', ') || '—'} → ${stage.outputs.map((port) => port.kind).join(', ') || '—'}`,
            })),
          },
          {
            kind: 'facts',
            heading: t('plugins.linksOf', { name: pipeline.name }),
            rows: pipeline.links.map((link) => ({
              id: `${link.from}-${link.to}`,
              label: `${link.from} → ${link.to}`,
              value:
                link.capacityClass !== null
                  ? t('plugins.capacityClass', { name: link.capacityClass })
                  : t('plugins.capacityFixed', { count: formatNumber(link.capacityFixed ?? 0) }),
            })),
          },
        ]);
  return [
    {
      id: 'overview',
      label: t('plugins.section.overview'),
      blocks: [
        { kind: 'text', text: metadata.description },
        ...reasonsBlock(detail.reasons, text),
        { kind: 'facts', rows: overviewFacts(metadata.id, metadata, text) },
      ],
    },
    {
      id: 'capabilities',
      label: t('plugins.section.capabilities'),
      blocks: [
        {
          kind: 'chips',
          groups: [
            { id: 'satellites', label: t('plugins.satellites'), chips: identifiers(metadata.supportedSatellites), empty: t('plugins.noSatellites') },
            { id: 'capabilities', label: t('plugins.capabilities'), chips: identifiers(metadata.capabilities), empty: t('plugins.noneDeclared') },
            { id: 'formats', label: t('plugins.outputFormats'), chips: identifiers(metadata.outputFormats), empty: t('plugins.noneDeclared') },
          ],
        },
      ],
    },
    {
      id: 'settings',
      label: t('plugins.section.settings'),
      blocks:
        metadata.configurationParameters.length === 0
          ? [{ kind: 'text', text: t('plugins.noParameters') }]
          : [
              { kind: 'text', text: t('plugins.parametersNote') },
              { kind: 'facts', heading: t('plugins.parameters'), rows: metadata.configurationParameters.map((parameter) => parameterRow(parameter, text)) },
            ],
    },
    { id: 'pipeline', label: t('plugins.section.pipeline'), blocks: pipelineBlocks },
  ];
}

/** The section ids of a plugin, before its detail is read. */
const SECTION_IDS = ['overview', 'capabilities', 'settings', 'pipeline'] as const;

interface DescriptionInput {
  readonly list: PluginList;
  /** The id of the plugin whose detail was asked for, and what came of it. */
  readonly detail: { readonly id: string | null; readonly data: PluginDetail | null; readonly pending: ReactNode };
}

/**
 * The Plugin Manager as a screen description (task 325): exactly the plugins the server registered,
 * valid or not, with their state; the chosen one with its 13 fields in four sections.
 */
export function pluginDescription({ list, detail }: DescriptionInput, text: PluginTexts): ScreenDescription {
  const { t } = text;
  const label = (id: (typeof SECTION_IDS)[number]) => t(`plugins.section.${id}`);
  const items = list.plugins.map((plugin): CollectionItem => {
    const base = {
      id: pluginItemId(plugin),
      name: plugin.name ?? t('plugins.unnamed'),
      description: `${plugin.protocol ?? t('plugins.unknownProtocol')} · ${plugin.version ?? t('plugins.unknownVersion')}`,
      state: stateOf(plugin.state, plugin.reasons, text),
      summary: {
        protocol: plugin.protocol ?? t('plugins.unknownProtocol'),
        version: plugin.version ?? t('plugins.unknownVersion'),
      },
    };
    // A plugin refused without an identifier has no detail to read: its reasons are all there is.
    if (plugin.id === null) {
      return { ...base, sections: [{ id: 'overview', label: label('overview'), blocks: reasonsBlock(plugin.reasons, text) }] };
    }
    const data = detail.id === plugin.id ? detail.data : null;
    if (data === null || data.id !== plugin.id) {
      return {
        ...base,
        sections: SECTION_IDS.map((id) => ({ id, label: label(id), blocks: [] })),
        pending: detail.id === plugin.id ? detail.pending : undefined,
      };
    }
    if (data.metadata === null) {
      return {
        ...base,
        sections: [
          { id: 'overview', label: label('overview'), blocks: [...reasonsBlock(data.reasons, text), { kind: 'text', text: t('plugins.metadataRefused') }] },
        ],
      };
    }
    return { ...base, sections: sectionsOf(data, data.metadata, text) };
  });
  return {
    module: 'plugin-manager',
    title: t('modules.pluginManager'),
    purpose: `${t('plugins.intro')} ${t('plugins.contract', { version: list.contract })}.`,
    noun: { one: t('plugins.noun.one'), many: t('plugins.noun.many') },
    summaryColumns: [
      { id: 'protocol', label: t('plugins.protocol') },
      { id: 'version', label: t('plugins.version') },
    ],
    items,
    empty: { title: t('plugins.emptyTitle'), text: t('plugins.emptyText') },
  };
}
