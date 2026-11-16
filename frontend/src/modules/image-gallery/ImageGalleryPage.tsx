// SPDX-License-Identifier: GPL-3.0-or-later

import { Images, RefreshCw } from 'lucide-react';
import { useEffect } from 'react';
import { Link, useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Pager } from '../../components/Pager';
import { Select } from '../../components/Select';
import { ThumbnailCard } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { type GalleryServices, useGallery } from './useGallery';

/** Page sizes the person can choose; the first is the default. */
export const PAGE_SIZES: readonly number[] = [24, 48, 96];
/** Where the viewer is (task 090); the link carries the page and size, so the viewer leads back to them. */
export const VIEWER_PATH = '/image-viewer';
const RECEPTION_PATH = '/pipeline-manager';
const SKELETON_CARDS = 8;

const APPLICATION_SERVICES: GalleryServices = { api, socket };

/** A positive whole number from the address, or `fallback`. */
function numberParam(value: string | null, fallback: number): number {
  if (value === null || !/^\d{1,7}$/.test(value)) return fallback;
  const n = Number(value);
  return n >= 1 ? n : fallback;
}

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
 * The Image Gallery: the images received, newest first, as a paged grid of real thumbnails. The
 * page and its size are in the address (`?page=2&size=48`), so back, forward and reload keep the
 * position. A notice says when new products arrived; the grid changes only when it is asked to.
 * With nothing received it says so and shows no sample image.
 */
export function ImageGalleryPage({ services = APPLICATION_SERVICES }: { readonly services?: GalleryServices }) {
  const { t, formatNumber } = useI18n();
  const [params, setParams] = useSearchParams();
  const sizeParam = numberParam(params.get('size'), PAGE_SIZES[0] ?? 24);
  const size = PAGE_SIZES.includes(sizeParam) ? sizeParam : (PAGE_SIZES[0] ?? 24);
  const page = numberParam(params.get('page'), 1);
  const gallery = useGallery(services, page, size);

  const total = gallery.status === 'ready' ? gallery.list.total : 0;
  const pageCount = Math.max(1, Math.ceil(total / size));
  // A page past the end (images were removed, or the address was edited) goes to the last one.
  const pastTheEnd = gallery.status === 'ready' && total > 0 && page > pageCount;
  useEffect(() => {
    if (pastTheEnd) {
      setParams({ page: String(pageCount), size: String(size) }, { replace: true });
    }
  }, [pastTheEnd, pageCount, size, setParams]);

  const go = (nextPage: number, nextSize: number = size) => {
    setParams({ page: String(nextPage), size: String(nextSize) });
  };

  const header = <PageHeader title={t('modules.imageGallery')} subtitle={t('gallery.intro')} />;
  // The place of the filter bar (task 092): between the header and the grid.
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
  return (
    <>
      {header}
      {showNotice && (
        <Alert tone="info" title={t('gallery.newImages')}>
          <Button size="small" onClick={gallery.reload}>
            <RefreshCw aria-hidden="true" />
            {t('gallery.reload')}
          </Button>
        </Alert>
      )}
      <Card>
        <CardBody>
          {list.total === 0 ? (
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
              <div className="gallery-toolbar">
                <span className="gallery-total" role="status">
                  {t('gallery.total', { count: formatNumber(list.total) })}
                </span>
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
              <ul className="thumb-grid" aria-label={t('gallery.listLabel')} aria-busy={gallery.refreshing}>
                {list.items.map((product) => (
                  <ThumbnailCard
                    key={product.id}
                    product={product}
                    to={{ pathname: VIEWER_PATH, search: `?product=${product.id}&page=${String(page)}&size=${String(size)}` }}
                  />
                ))}
              </ul>
              <Pager page={Math.min(page, pageCount)} pageCount={pageCount} onPage={go} />
            </>
          )}
        </CardBody>
      </Card>
    </>
  );
}
