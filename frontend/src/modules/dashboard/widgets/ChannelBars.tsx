// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import { useRequest } from '../../../api/useRequest';
import { useI18n } from '../../../i18n/useI18n';
import { localized } from '../../product-catalog/catalogSearch';
import { useChannelLookup } from '../../product-catalog/useCatalog';
import { useWidgetServices } from './services';

/** The channels with a bar: as many as the row of the approved mockup has. */
const CHANNELS = 7;

/** How many images of each channel the station has; choosing one shows only its images (task 414). Nothing when the index cannot say. */
export function ChannelBars({ newest, chosen, onChoose }: { readonly newest: string; readonly chosen: string | null; readonly onChoose: (channel: string | null) => void }) {
  const { t, formatNumber, language } = useI18n();
  const { content } = useWidgetServices();
  const { getProductFacets } = content.api;
  const describe = useChannelLookup(content.api);
  // Another newest image means other counts.
  const load = useCallback((signal: AbortSignal) => (getProductFacets === undefined || newest === '' ? Promise.resolve(null) : getProductFacets({ media: 'image' }, { signal }).catch(() => null)), [getProductFacets, newest]);
  const facets = useRequest(load).data;
  if (facets === null) return null;
  const satellite = [...facets.satellite.values].sort((a, b) => b.count - a.count)[0]?.value ?? null;
  const channels = [...facets.channel.values].sort((a, b) => b.count - a.count).slice(0, CHANNELS);
  const most = channels[0]?.count ?? 0;
  if (most === 0) return null;
  return (
    <div className="channel-bars" role="group" aria-label={t('chain.channels.label')}>
      {channels.map(({ value, count }) => {
        const described = describe(satellite, value);
        return (
          <button
            key={value}
            type="button"
            aria-pressed={chosen === value}
            onClick={() => {
              onChoose(chosen === value ? null : value);
            }}
          >
            <span>
              <b>{t('chain.channels.short', { channel: value })}</b> <span className="channel-count">{formatNumber(count)}</span>
            </span>
            <span className="channel-name">{described === null ? '\u00a0' : localized(described.shortName, language)}</span>
            <span className="channel-bar" aria-hidden="true">
              <i style={{ width: `${String((count / most) * 100)}%` }} />
            </span>
          </button>
        );
      })}
    </div>
  );
}
