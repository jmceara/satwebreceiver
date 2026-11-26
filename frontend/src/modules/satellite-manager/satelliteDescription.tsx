// SPDX-License-Identifier: GPL-3.0-or-later

import type { SatelliteProfileView, SatelliteStatus, Verified } from '../../api/types';
import { Badge } from '../../components/Badge';
import type { TranslationKey } from '../../i18n/catalog';
import type { I18n } from '../../i18n/context';
import type { CollectionItem, ItemAction, ItemSection, ItemState, SectionBlock } from '../../shared/collection';

export type SatelliteTexts = Pick<I18n, 't' | 'formatNumber'>;

/**
 * The standard state of a profile from its operational status; the status in words is the reason,
 * so the word is always there whatever the style draws.
 */
export function satelliteState(status: SatelliteStatus, { t }: SatelliteTexts): ItemState {
  const reason = t(`satellites.status.${status}` as TranslationKey);
  switch (status) {
    case 'transmitting':
      return { name: 'Available', reason };
    case 'standby':
      return { name: 'Warning', reason };
    case 'not-transmitting':
      return { name: 'Stopped', reason };
    case 'decommissioned':
      return { name: 'Unsupported', reason };
  }
}

/** The source and the date of a verified value, always shown with it. */
function provenance(verified: Verified<unknown>, { t }: SatelliteTexts): string {
  return `${t('satellites.source')}: ${verified.source} · ${t('satellites.verifiedOn')}: ${verified.verifiedOn}`;
}

function megahertz(hz: number, { t, formatNumber }: SatelliteTexts): string {
  return t('satellites.megahertz', { value: formatNumber(hz / 1_000_000, { maximumFractionDigits: 6 }) });
}

/** Orbit and position in one line: *Geostationary · 75 degrees*, or the other orbit. */
function orbitLine(view: SatelliteProfileView, text: SatelliteTexts): string {
  const { orbit } = view.profile;
  if (orbit.type === 'geostationary') {
    const degrees = text.t('satellites.degrees', { value: text.formatNumber(orbit.longitudeDegrees.value, { maximumFractionDigits: 4 }) });
    return `${text.t('satellites.geostationary')} · ${degrees}`;
  }
  return text.t('satellites.otherOrbit');
}

/** The frequency in effect of the first transmission: the operator's override when there is one. */
function downlink(view: SatelliteProfileView, text: SatelliteTexts): string {
  const first = view.profile.transmissions[0];
  if (first === undefined) return '—';
  const effective = view.effectiveTransmissions.find((item) => item.id === first.id);
  return megahertz(effective?.frequencyHz ?? first.frequencyHz.value, text);
}

function overview(view: SatelliteProfileView, pipelineId: string, text: SatelliteTexts): SectionBlock[] {
  const { t, formatNumber } = text;
  const { profile } = view;
  const blocks: SectionBlock[] = [];
  if (view.selectedBy.includes(pipelineId)) blocks.push({ kind: 'text', text: t('satellites.selectedHere', { id: pipelineId }) });
  if (view.selectedBy.length > 0) blocks.push({ kind: 'text', text: t('satellites.inUse', { pipelines: view.selectedBy.join(', ') }) });
  const orbit =
    profile.orbit.type === 'geostationary'
      ? [
          { id: 'orbit', label: t('satellites.orbit'), value: t('satellites.geostationary') },
          {
            id: 'longitude',
            label: t('satellites.longitude'),
            value: t('satellites.degrees', { value: formatNumber(profile.orbit.longitudeDegrees.value, { maximumFractionDigits: 4 }) }),
            note: provenance(profile.orbit.longitudeDegrees, text),
          },
        ]
      : [
          { id: 'orbit', label: t('satellites.orbit'), value: t('satellites.otherOrbit') },
          {
            id: 'orbital-data',
            label: t('satellites.orbitalData'),
            value: profile.orbit.orbitalDataReference.value,
            note: provenance(profile.orbit.orbitalDataReference, text),
          },
        ];
  blocks.push({
    kind: 'facts',
    rows: [
      { id: 'operator', label: t('satellites.operator'), value: profile.operator },
      { id: 'version', label: t('satellites.profileVersion'), value: profile.profileVersion },
      ...orbit,
      {
        id: 'status',
        label: t('satellites.statusLabel'),
        value: t(`satellites.status.${profile.status.value}` as TranslationKey),
        note: provenance(profile.status, text),
      },
    ],
  });
  return blocks;
}

/** One block per transmission: the frequency in effect (an override is identified next to the verified one), polarization, symbol rate, plugin and source. */
function transmissions(view: SatelliteProfileView, text: SatelliteTexts): SectionBlock[] {
  const { t } = text;
  return view.profile.transmissions.map((transmission): SectionBlock => {
    const effective = view.effectiveTransmissions.find((item) => item.id === transmission.id);
    const overridden = effective?.overridden === true;
    return {
      kind: 'facts',
      heading: transmission.id,
      rows: [
        {
          id: 'frequency',
          label: t('satellites.frequency'),
          value: (
            <>
              {megahertz(effective?.frequencyHz ?? transmission.frequencyHz.value, text)}
              {overridden && (
                <>
                  {' '}
                  <Badge tone="attention">{t('satellites.override')}</Badge>
                </>
              )}
            </>
          ),
          note: overridden
            ? `${t('satellites.verifiedFrequency', { frequency: megahertz(transmission.frequencyHz.value, text) })} · ${provenance(transmission.frequencyHz, text)}`
            : provenance(transmission.frequencyHz, text),
        },
        {
          id: 'polarization',
          label: t('satellites.polarization'),
          value: t(`satellites.polarizations.${transmission.polarization}` as TranslationKey),
        },
        { id: 'symbol-rate', label: t('satellites.symbolRate'), value: transmission.symbolRateReference ?? t('satellites.noSymbolRate'), mono: true },
        { id: 'plugin', label: t('satellites.plugin'), value: transmission.plugin, mono: true },
      ],
    };
  });
}

function receptions(view: SatelliteProfileView, { t }: SatelliteTexts): SectionBlock[] {
  if (view.selectedBy.length === 0) return [{ kind: 'text', text: t('satellites.noReceptions') }];
  return [
    {
      kind: 'facts',
      rows: view.selectedBy.map((id) => ({ id, label: t('satellites.pipeline', { id }), value: t('satellites.activeSatellite') })),
    },
  ];
}

export interface SatelliteItemInput {
  readonly view: SatelliteProfileView;
  /** The pipeline the action applies to. */
  readonly pipelineId: string;
  readonly busy: boolean;
  /** Whether the account may select (`satellites.manage`). */
  readonly canSelect: boolean;
  readonly onSelect: () => void;
}

/** One profile as an item of the collection screen (task 329). */
export function satelliteItem({ view, pipelineId, busy, canSelect, onSelect }: SatelliteItemInput, text: SatelliteTexts): CollectionItem {
  const { t } = text;
  const { profile } = view;
  const active = view.selectedBy.includes(pipelineId);
  const plugins = [...new Set(profile.transmissions.map((transmission) => transmission.plugin))].join(', ');
  const actions: ItemAction[] = canSelect
    ? [{ id: 'select', primary: true, label: active ? t('satellites.activeSatellite') : t('satellites.select'), disabled: active || busy, onAct: onSelect }]
    : [];
  const sections: ItemSection[] = [
    { id: 'overview', label: t('satellites.section.overview'), blocks: overview(view, pipelineId, text) },
    { id: 'transmissions', label: t('satellites.transmissions'), blocks: transmissions(view, text) },
    { id: 'receptions', label: t('satellites.section.receptions'), blocks: receptions(view, text) },
  ];
  return {
    id: profile.id,
    name: profile.name,
    description: profile.operator,
    state: satelliteState(profile.status.value, text),
    tag: view.selectedBy.length > 0 ? t('satellites.active') : view.suggested ? t('satellites.suggested') : undefined,
    summary: { orbit: orbitLine(view, text), frequency: downlink(view, text), plugin: plugins === '' ? '—' : plugins },
    actions,
    alert: profile.synthetic ? { tone: 'attention', title: t('satellites.synthetic'), text: t('satellites.syntheticText') } : undefined,
    sections,
  };
}
