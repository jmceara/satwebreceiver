// SPDX-License-Identifier: GPL-3.0-or-later

import { BookOpen, SearchX } from 'lucide-react';
import { useId, useState } from 'react';

import { api as applicationApi } from '../../api';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { searchCatalog } from './catalogSearch';
import { ChannelCard, ColourProductCard, KindCard } from './ChannelCard';
import { type CatalogApi, useCatalog } from './useCatalog';

/**
 * The Product Catalog: per satellite, every product kind and channel the station can receive, with
 * what each shows, its wavelength, whether the active transmission carries it, how many images the
 * index holds and when the last one arrived. The descriptions are the plugin's; the counts are the
 * index's. A value the index holds that no catalog describes is listed as such, never described by
 * guess. The search replaces the lists while the box is not empty.
 */
export function ProductCatalogPage({ api = applicationApi }: { readonly api?: CatalogApi }) {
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
                <ColourProductCard
                  satellite={satellite.id}
                  enhanced={satellite.productKinds.find((kind) => kind.id === 'enhanced')}
                />
              </ul>
            </section>
          )}
        </>
      )}
    </>
  );
}
