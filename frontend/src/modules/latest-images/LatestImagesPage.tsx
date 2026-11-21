// SPDX-License-Identifier: GPL-3.0-or-later

import { Satellite as SatelliteIcon, SquareDashed } from 'lucide-react';
import { useCallback, useId, useMemo, useState } from 'react';

import { api, socket } from '../../api';
import type { CatalogSatellite, LatestProduct, ProductCatalog } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { type DescribedChannel, localized } from '../product-catalog/catalogSearch';
import { LatestImageCard } from './LatestImageCard';
import { type LatestImagesServices, useLatestImages, useNow } from './useLatestImages';

const APPLICATION_SERVICES: LatestImagesServices = { api, socket };

interface Section {
  readonly id: string;
  readonly title: string;
  readonly repeatMinutes: number | null;
  readonly items: readonly LatestProduct[];
}

/** The cards of a satellite grouped by product kind in the order of the catalog, then the kinds it does not describe. */
export function sectionsOf(
  items: readonly LatestProduct[],
  catalog: CatalogSatellite | null,
  language: 'en' | 'pt-BR',
  unknownTitle: (id: string) => string,
): readonly Section[] {
  const channelOrder = (channel: string | null): number => {
    const position = catalog?.channels.findIndex((c) => c.id === channel) ?? -1;
    return position < 0 ? Number.MAX_SAFE_INTEGER : position;
  };
  const sorted = [...items].sort(
    (a, b) =>
      channelOrder(a.channel) - channelOrder(b.channel) ||
      (a.channel ?? '').localeCompare(b.channel ?? '') ||
      (a.region ?? '').localeCompare(b.region ?? '') ||
      (a.title ?? '').localeCompare(b.title ?? ''),
  );
  const sections: Section[] = [];
  for (const kind of catalog?.productKinds ?? []) {
    const own = sorted.filter((item) => item.productType === kind.id);
    if (own.length === 0) continue;
    sections.push(
      kind.described
        ? { id: kind.id, title: localized(kind.name, language), repeatMinutes: kind.nominalRepeatMinutes, items: own }
        : { id: kind.id, title: unknownTitle(kind.id), repeatMinutes: null, items: own },
    );
  }
  for (const item of sorted) {
    if (sections.some((section) => section.id === item.productType)) continue;
    sections.push({
      id: item.productType,
      title: unknownTitle(item.productType),
      repeatMinutes: null,
      items: sorted.filter((other) => other.productType === item.productType),
    });
  }
  return sections;
}

function describedChannel(catalog: CatalogSatellite | null, id: string | null): DescribedChannel | null {
  const found = catalog?.channels.find((c) => c.id === id);
  return found?.described === true ? found : null;
}

/**
 * Latest Images: for one satellite, the newest image of every product the station receives (one card
 * per product kind, channel and region) with its preview, age and reception status, and a "Stale"
 * mark when it is older than twice the nominal repeat time of its product. Updated by the product
 * index notices only; the page never polls.
 */
export function LatestImagesPage({ services = APPLICATION_SERVICES }: { readonly services?: LatestImagesServices }) {
  const { t, language } = useI18n();
  const selectId = useId();
  const [chosen, setChosen] = useState<string | null>(null);
  const now = useNow();
  const { getSatellites, getCatalog } = services.api;
  const loadSatellites = useCallback((signal: AbortSignal) => getSatellites({ signal }), [getSatellites]);
  const satellites = useRequest(loadSatellites);
  // The catalog describes; it is never required, so a failure only leaves the cards undescribed.
  const loadCatalog = useCallback(
    (signal: AbortSignal): Promise<ProductCatalog | null> =>
      getCatalog === undefined ? Promise.resolve(null) : getCatalog({ signal }).catch(() => null),
    [getCatalog],
  );
  const catalog = useRequest(loadCatalog).data;

  const profiles = useMemo(
    () => satellites.data?.profiles.map((view) => ({ id: view.profile.id, name: view.profile.name })) ?? [],
    [satellites.data],
  );
  const active =
    satellites.data?.selections.find((s) => s.profileId !== null)?.profileId ?? satellites.data?.suggestion ?? null;
  const satellite = profiles.find((p) => p.id === chosen)?.id ?? profiles.find((p) => p.id === active)?.id ?? profiles[0]?.id ?? null;
  const latest = useLatestImages(services, satellite);

  const header = <PageHeader title={t('modules.latestImages')} subtitle={t('latestImages.intro')} />;
  if (satellites.data === null) {
    return (
      <>
        {header}
        {satellites.status === 'error' ? <ErrorBlock error={satellites.error} onRetry={satellites.reload} /> : <LoadingIndicator />}
      </>
    );
  }
  if (profiles.length === 0 || satellite === null) {
    return (
      <>
        {header}
        <EmptyState icon={SatelliteIcon} title={t('latestImages.noSatellitesTitle')}>
          {t('latestImages.noSatellitesText')}
        </EmptyState>
      </>
    );
  }
  const catalogSatellite = catalog?.satellites.find((s) => s.id.toLowerCase() === satellite.toLowerCase()) ?? null;

  let body;
  if (latest.status === 'error') {
    body = <ErrorBlock error={latest.error} onRetry={latest.reload} />;
  } else if (latest.status === 'loading') {
    body = <LoadingIndicator />;
  } else if (latest.items.length === 0) {
    body = (
      <EmptyState icon={SquareDashed} title={t('latestImages.emptyTitle')}>
        {t('latestImages.emptyText')}
      </EmptyState>
    );
  } else {
    body = sectionsOf(latest.items, catalogSatellite, language, (id) => t('latestImages.unknownKind', { id })).map((section) => (
      <section key={section.id} aria-labelledby={`${selectId}-${section.id}`} className="latest-section">
        <h2 id={`${selectId}-${section.id}`}>{section.title}</h2>
        <ul className="latest-grid">
          {section.items.map((product) => (
            <LatestImageCard
              key={product.id}
              product={product}
              channel={describedChannel(catalogSatellite, product.channel)}
              repeatMinutes={section.repeatMinutes}
              now={now}
            />
          ))}
        </ul>
      </section>
    ));
  }

  return (
    <>
      {header}
      <div className="latest-controls">
        <label htmlFor={selectId}>{t('latestImages.satellite')}</label>
        <Select
          id={selectId}
          value={satellite}
          onChange={(event) => {
            setChosen(event.target.value);
          }}
        >
          {profiles.map((p) => (
            <option key={p.id} value={p.id}>
              {p.name}
            </option>
          ))}
        </Select>
        <span className="latest-live">{t('latestImages.live')}</span>
      </div>
      {body}
    </>
  );
}
