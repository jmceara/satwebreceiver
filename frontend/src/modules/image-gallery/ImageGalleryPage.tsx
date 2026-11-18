// SPDX-License-Identifier: GPL-3.0-or-later

import { Columns2, Images, RefreshCw, SearchX } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState } from 'react';
import { Link, useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import type { ProductItem } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { Icon } from '../../components/Icon';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Pager } from '../../components/Pager';
import { Select } from '../../components/Select';
import { ThumbnailCard } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { localized } from '../product-catalog/catalogSearch';
import { useChannelLookup } from '../product-catalog/useCatalog';
import { comparisonLink } from '../image-comparison/comparison';
import { CompareBar, useCompareSelection } from './CompareSelection';
import { FilterBar } from './FilterBar';
import {
  activeFilterCount,
  type GalleryFilters,
  type GalleryView,
  hasOrganization,
  listingSearch,
  NO_FILTERS,
  type Organization,
  PAGE_SIZES,
  parseView,
  readOrganization,
  saveOrganization,
  viewParams,
} from './galleryView';
import { GroupedGrid } from './GroupedGrid';
import { OrganizeControls } from './OrganizeControls';
import { type GalleryServices, useFacets, useGallery } from './useGallery';

export { PAGE_SIZES };
/** Where the viewer is (task 090); the link carries the page, the size, the filters and the organization, so the viewer leads back to them. */
export const VIEWER_PATH = '/image-viewer';
const RECEPTION_PATH = '/pipeline-manager';
const SKELETON_CARDS = 8;

const APPLICATION_SERVICES: GalleryServices = { api, socket };

function Skeleton() {
  const { t } = useI18n();
  return (
    <ul className="thumb-grid" aria-busy="true" aria-label={t('gallery.loading')}>
      {Array.from({ length: SKELETON_CARDS }, (_, index) => (
        // The skeleton cards have no identity: they are replaced by the real ones.
        <li key={index} className="thumb-card thumb-skeleton" aria-hidden="true">
          <div className="thumb-box" />
          <div className="thumb-body">
            <span className="thumb-line" />
            <span className="thumb-line short" />
          </div>
        </li>
      ))}
    </ul>
  );
}

/**
 * The Image Gallery: the images received as a paged grid of real thumbnails, filtered, sorted and
 * optionally grouped on the server (task 092). The whole view, the filters, the sort, the grouping,
 * the page and its size, is in the address (`?page=2&size=48&channel=C13&sort=satellite`), so back,
 * forward and reload keep it and a copied address opens the same view; only the last sort and
 * grouping are remembered in the browser. A notice says when new products arrived; the grid changes
 * only when it is asked to. With nothing received it says so, and with filters that match nothing it
 * says that instead; it never shows a sample image.
 */
export function ImageGalleryPage({ services = APPLICATION_SERVICES }: { readonly services?: GalleryServices }) {
  const { t, formatNumber, language } = useI18n();
  const describe = useChannelLookup(services.api);
  const getExports = services.api.getProductExports;
  const exportApi = useMemo(() => (getExports === undefined ? undefined : { getProductExports: getExports }), [getExports]);
  // The short name of a channel from the product catalog; none while it loads or when it does not describe it.
  const channelName = (product: ProductItem): string | null => {
    const channel = describe(product.satellite, product.channel);
    return channel === null ? null : localized(channel.shortName, language);
  };
  const [params, setParams] = useSearchParams();
  const [remembered, setRemembered] = useState(readOrganization);
  const view = useMemo(() => parseView(params, remembered), [params, remembered]);
  const { page, size, filters } = view;
  const [reloads, setReloads] = useState(0);
  const gallery = useGallery(services, view);
  const selection = useCompareSelection();
  const facets = useFacets(services, filters, reloads);
  const filtered = activeFilterCount(filters) > 0;
  // The organization was written in the address: it stays there while the filters and the page change.
  const explicit = hasOrganization(params);

  const navigate = useCallback(
    (next: GalleryView, explicitOrganization: boolean, replace = false) => {
      setParams(viewParams(next, explicitOrganization), { replace });
    },
    [setParams],
  );

  const total = gallery.status === 'ready' ? gallery.list.total : 0;
  const pageCount = Math.max(1, Math.ceil(total / size));
  // A page past the end (images were removed, or the address was edited) goes to the last one.
  const pastTheEnd = gallery.status === 'ready' && total > 0 && page > pageCount;
  useEffect(() => {
    if (pastTheEnd) navigate({ ...view, page: pageCount }, explicit, true);
  }, [pastTheEnd, pageCount, navigate, view, explicit]);

  const go = (nextPage: number, nextSize: number = size) => {
    navigate({ ...view, page: nextPage, size: nextSize }, explicit);
  };
  // A change of the filters starts again from the first page.
  const filter = (next: GalleryFilters) => {
    navigate({ ...view, filters: next, page: 1 }, explicit);
  };
  const organize = (next: Organization) => {
    saveOrganization(next);
    setRemembered(next);
    navigate({ ...view, ...next, page: 1 }, true);
  };
  const reload = () => {
    if (gallery.status !== 'loading') {
      setReloads((n) => n + 1);
      gallery.reload();
    }
  };

  const header = <PageHeader title={t('modules.imageGallery')} subtitle={t('gallery.intro')} />;
  if (gallery.status === 'loading') {
    return (
      <>
        {header}
        <Card>
          <CardBody>
            <Skeleton />
          </CardBody>
        </Card>
      </>
    );
  }
  if (gallery.status === 'error') {
    return (
      <>
        {header}
        <ErrorBlock error={gallery.error} onRetry={gallery.reload} />
      </>
    );
  }

  const { list } = gallery;
  const showNotice = gallery.changes > 0 && page === 1;
  const listing = listingSearch(view).toString();
  const link = (product: { readonly id: string }) => ({
    pathname: VIEWER_PATH,
    search: `?product=${product.id}&page=${String(page)}&size=${String(size)}${listing === '' ? '' : `&${listing}`}`,
  });
  // Nothing received at all: no bar, nothing to filter.
  const nothingReceived = list.total === 0 && !filtered;
  return (
    <>
      {header}
      {showNotice && (
        <Alert tone="info" title={t('gallery.newImages')}>
          <Button size="small" onClick={reload}>
            <RefreshCw aria-hidden="true" />
            {t('gallery.reload')}
          </Button>
        </Alert>
      )}
      <Card>
        <CardBody>
          {nothingReceived ? (
            <EmptyState
              icon={Images}
              title={t('gallery.emptyTitle')}
              action={
                <Link className="button button-secondary" to={RECEPTION_PATH}>
                  {t('gallery.emptyAction')}
                </Link>
              }
            >
              {t('gallery.emptyText')}
            </EmptyState>
          ) : (
            <>
              <FilterBar filters={filters} facets={facets} onChange={filter} />
              <div className="gallery-toolbar">
                <span className="gallery-total" role="status">
                  {t(filtered ? 'gallery.matching' : 'gallery.total', { count: formatNumber(list.total) })}
                </span>
                <Button
                  variant="secondary"
                  size="small"
                  aria-pressed={selection.active}
                  onClick={() => {
                    selection.setActive(!selection.active);
                  }}
                >
                  <Icon icon={Columns2} />
                  {t('comparison.selectMode')}
                </Button>
                <OrganizeControls organization={{ sort: view.sort, order: view.order, group: view.group }} onChange={organize} />
                <label className="gallery-size">
                  <span>{t('gallery.pageSize')}</span>
                  <Select
                    value={size}
                    onChange={(event) => {
                      go(1, Number(event.target.value));
                    }}
                  >
                    {PAGE_SIZES.map((option) => (
                      <option key={option} value={option}>
                        {formatNumber(option)}
                      </option>
                    ))}
                  </Select>
                </label>
              </div>
              {selection.active && (
                <CompareBar
                  selection={selection}
                  compareTo={(a, b) => comparisonLink(params, a, b)}
                />
              )}
              {list.total === 0 ? (
                <EmptyState
                  icon={SearchX}
                  title={t('gallery.emptyFilteredTitle')}
                  action={
                    <Button
                      onClick={() => {
                        filter(NO_FILTERS);
                      }}
                    >
                      {t('gallery.emptyFilteredAction')}
                    </Button>
                  }
                >
                  {t('gallery.emptyFilteredText')}
                </EmptyState>
              ) : (
                <>
                  {list.groups === undefined ? (
                    <ul className="thumb-grid" aria-label={t('gallery.listLabel')} aria-busy={gallery.refreshing}>
                      {list.items.map((product) => (
                        <ThumbnailCard key={product.id} product={product} to={link(product)} channelName={channelName(product)} exportApi={exportApi} selection={selection.active ? selection.cardOf(product) : undefined} />
                      ))}
                    </ul>
                  ) : (
                    <>
                      {list.groups.truncated && <p className="field-help">{t('gallery.group.more')}</p>}
                      <GroupedGrid items={list.items} groups={list.groups} link={link} busy={gallery.refreshing} channelName={channelName} exportApi={exportApi} selection={selection.active ? selection.cardOf : undefined} />
                    </>
                  )}
                  <Pager page={Math.min(page, pageCount)} pageCount={pageCount} onPage={go} />
                </>
              )}
            </>
          )}
        </CardBody>
      </Card>
    </>
  );
}
