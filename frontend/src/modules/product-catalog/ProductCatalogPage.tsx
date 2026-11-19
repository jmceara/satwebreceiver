// SPDX-License-Identifier: GPL-3.0-or-later

import { BookOpen, SearchX } from 'lucide-react';
import { useCallback, useId, useState } from 'react';

import { api as applicationApi } from '../../api';
import { enhancedProductsApi } from '../../api/enhancedProducts';
import { useRequest } from '../../api/useRequest';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { searchCatalog } from './catalogSearch';
import { ChannelCard, ColourProductCard, KindCard, type FalseColourInfo } from './ChannelCard';
import { type CatalogApi, useCatalog } from './useCatalog';

/**
 * The Product Catalog: per satellite, every product kind and channel the station can receive, with
 * what each shows, its wavelength, whether the active transmission carries it, how many images the
 * index holds and when the last one arrived. The descriptions are the plugin's; the counts are the
 * index's. A value the index holds that no catalog describes is listed as such, never described by
 * guess. The search replaces the lists while the box is not empty.
 */
/** Where the catalog reads what the station does about the false colour of a satellite (task 249). */
export type FalseColourSource = (satellite: string, signal: AbortSignal) => Promise<FalseColourInfo>;

const APPLICATION_PRODUCTS = enhancedProductsApi(applicationApi);

/** The application's: the rules of automatic enhanced products and the count of their false colour outputs. */
export const APPLICATION_FALSE_COLOUR: FalseColourSource = async (satellite, signal) => {
  const state = await APPLICATION_PRODUCTS.getState({ signal });
  const rules = state.rules.filter((rule) => rule.kind === 'false-colour').map((rule) => rule.id);
  const facets = await applicationApi.getProductFacets({ satellite: [satellite], media: 'image' }, { signal });
  const count = (facets.rule?.values ?? []).filter((value) => rules.includes(value.value)).reduce((sum, value) => sum + value.count, 0);
  const enabled = state.enabled && state.rules.some((rule) => rule.kind === 'false-colour' && rule.enabled && rule.problem === null);
  return { enabled, rules, count };
};

export function ProductCatalogPage({
  api = applicationApi,
  falseColour = APPLICATION_FALSE_COLOUR,
}: {
  readonly api?: CatalogApi;
  readonly falseColour?: FalseColourSource | undefined;
}) {
  const { t, language } = useI18n();
  const catalog = useCatalog(api);
  const [chosen, setChosen] = useState<string | null>(null);
  const [query, setQuery] = useState('');
  const selectId = useId();
  const searchId = useId();
  const header = <PageHeader title={t('modules.productCatalog')} subtitle={t('productCatalog.intro')} />;

  if (catalog.data === null) {
    return (
      <>
        {header}
        {catalog.status === 'error' ? (
          <ErrorBlock error={catalog.error} onRetry={catalog.reload} />
        ) : (
          <LoadingIndicator />
        )}
      </>
    );
  }
  const satellites = catalog.data.satellites;
  if (satellites.length === 0) {
    return (
      <>
        {header}
        <EmptyState icon={BookOpen} title={t('productCatalog.noSatellitesTitle')}>
          {t('productCatalog.noSatellitesText')}
        </EmptyState>
      </>
    );
  }
  const satellite = satellites.find((s) => s.id === chosen) ?? satellites[0];
  if (satellite === undefined) return header;
  const searching = query.trim() !== '';
  const found = searchCatalog(satellite, query, language);
  const shown = searching ? found : { channels: satellite.channels, kinds: satellite.productKinds };
  const received = satellite.productKinds.reduce((sum, kind) => sum + kind.count, 0);

  return (
    <>
      {header}
      <div className="catalog-controls">
        <div className="catalog-control">
          <label htmlFor={selectId}>{t('productCatalog.satellite')}</label>
          <Select
            id={selectId}
            value={satellite.id}
            onChange={(event) => {
              setChosen(event.target.value);
            }}
          >
            {satellites.map((s) => (
              <option key={s.id} value={s.id}>
                {s.name}
              </option>
            ))}
          </Select>
        </div>
        <div className="catalog-control grow">
          <label htmlFor={searchId}>{t('productCatalog.search')}</label>
          <Input
            id={searchId}
            type="search"
            value={query}
            placeholder={t('productCatalog.searchHint')}
            onChange={(event) => {
              setQuery(event.target.value);
            }}
          />
        </div>
      </div>
      {received === 0 && <p className="catalog-note">{t('productCatalog.noneReceived')}</p>}
      {searching && shown.channels.length === 0 && shown.kinds.length === 0 ? (
        <EmptyState icon={SearchX} title={t('productCatalog.noResultsTitle')}>
          {t('productCatalog.noResultsText', { query: query.trim() })}
        </EmptyState>
      ) : (
        <>
          {shown.kinds.length > 0 && (
            <section aria-labelledby={`${selectId}-kinds`} className="catalog-section">
              <h2 id={`${selectId}-kinds`}>{t('productCatalog.kinds')}</h2>
              <ul className="catalog-grid">
                {shown.kinds.map((kind) => (
                  <KindCard key={kind.id} satellite={satellite.id} kind={kind} />
                ))}
              </ul>
            </section>
          )}
          {shown.channels.length > 0 && (
            <section aria-labelledby={`${selectId}-channels`} className="catalog-section">
              <h2 id={`${selectId}-channels`}>{t('productCatalog.channels')}</h2>
              <ul className="catalog-grid">
                {shown.channels.map((channel) => (
                  <ChannelCard key={channel.id} satellite={satellite.id} channel={channel} />
                ))}
              </ul>
            </section>
          )}
          {!searching && satellite.productKinds.some((kind) => kind.id === 'image-abi') && (
            <section aria-labelledby={`${selectId}-colour`} className="catalog-section">
              <h2 id={`${selectId}-colour`}>{t('productCatalog.colourProducts')}</h2>
              <ul className="catalog-grid">
                <FalseColourCard
                  satellite={satellite.id}
                  enhanced={satellite.productKinds.find((kind) => kind.id === 'enhanced')}
                  source={falseColour}
                />
              </ul>
            </section>
          )}
        </>
      )}
    </>
  );
}

/** The false colour card with what the rules do about it; while that is not known the card says what the index holds. */
function FalseColourCard({
  satellite,
  enhanced,
  source,
}: {
  readonly satellite: string;
  readonly enhanced: Parameters<typeof ColourProductCard>[0]['enhanced'];
  readonly source: FalseColourSource;
}) {
  const load = useCallback((signal: AbortSignal) => source(satellite, signal), [source, satellite]);
  const info = useRequest(load);
  return <ColourProductCard satellite={satellite} enhanced={enhanced} falseColour={info.status === 'success' ? info.data : null} />;
}
