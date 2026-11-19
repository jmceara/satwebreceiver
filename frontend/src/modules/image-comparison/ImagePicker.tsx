// SPDX-License-Identifier: GPL-3.0-or-later

import { SearchX } from 'lucide-react';
import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { ProductItem, ProductQuery } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Modal } from '../../components/Modal';
import { Pager } from '../../components/Pager';
import { Switch } from '../../components/Switch';
import { thumbnailUrl } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';

/** Images per page of the picker. */
export const PICKER_PAGE_SIZE = 8;

/** What the picker needs from the application: the same list query as the gallery. */
export type PickerApi = Pick<ApiClient, 'getProducts'>;

/** What the picker pre-filters by: the product the person is looking at. */
export interface PickerBase {
  readonly id: string;
  readonly satellite: string | null;
  readonly channel: string | null;
  readonly region: string | null;
}

interface ImagePickerProps {
  readonly open: boolean;
  readonly api: PickerApi;
  /** The image the second one is chosen for: it is never offered, and its satellite, channel and region pre-filter the list. */
  readonly base: PickerBase;
  readonly onChoose: (product: ProductItem) => void;
  readonly onCancel: () => void;
  /** The title and the introduction, when the picker is not used to choose a second image to compare with. */
  readonly title?: string | undefined;
  readonly intro?: string | undefined;
}

/** The list query of the picker: images, newest first, pre-filtered like the image they are compared with. */
export function pickerQuery(base: PickerBase, restricted: boolean, page: number): ProductQuery {
  return {
    media: 'image',
    limit: PICKER_PAGE_SIZE,
    offset: (page - 1) * PICKER_PAGE_SIZE,
    ...(restricted && base.satellite !== null ? { satellite: [base.satellite] } : {}),
    ...(restricted && base.channel !== null ? { channel: [base.channel] } : {}),
    ...(restricted && base.region !== null ? { region: [base.region] } : {}),
  };
}

function Choices({ api, base, restricted, page, onPage, onChoose }: {
  readonly api: PickerApi;
  readonly base: PickerBase;
  readonly restricted: boolean;
  readonly page: number;
  readonly onPage: (page: number) => void;
  readonly onChoose: (product: ProductItem) => void;
}) {
  const { t, formatDateTime, formatNumber } = useI18n();
  const { id, satellite, channel, region } = base;
  const load = useCallback(
    (signal: AbortSignal) => api.getProducts(pickerQuery({ id, satellite, channel, region }, restricted, page), { signal }),
    [api, id, satellite, channel, region, restricted, page],
  );
  const request = useRequest(load);
  if (request.data === null) {
    return request.status === 'error' ? <ErrorBlock error={request.error} onRetry={request.reload} /> : <LoadingIndicator />;
  }
  const list = request.data;
  // The image itself is not offered; the page keeps its number of rows less one at most.
  const items = list.items.filter((item) => item.id !== base.id);
  const pageCount = Math.max(1, Math.ceil(list.total / PICKER_PAGE_SIZE));
  return (
    <>
      <p className="gallery-selection-text" role="status">
        {t('comparison.picker.count', { count: formatNumber(list.total) })}
      </p>
      {items.length === 0 ? (
        <EmptyState icon={SearchX} title={t('comparison.picker.emptyTitle')}>{t('comparison.picker.emptyText')}</EmptyState>
      ) : (
        <ul className="picker-list" aria-label={t('comparison.picker.listLabel')}>
          {items.map((item) => (
            <li key={item.id}>
              <button
                type="button"
                className="picker-item"
                onClick={() => {
                  onChoose(item);
                }}
              >
                <img className="picker-thumb" src={thumbnailUrl(item.id)} alt="" loading="lazy" />
                <span className="picker-text">
                  <span className="picker-title">
                    {item.satellite ?? t('gallery.unknown')} · {item.channel === null ? t('gallery.unknown') : t('gallery.channel', { channel: item.channel })}
                    {item.region === null ? '' : ` · ${item.region}`}
                  </span>
                  <time dateTime={item.time}>{formatDateTime(new Date(item.time), 'utc')}</time>
                  <span>
                    <Badge>{t(`gallery.status.${item.status}`)}</Badge>
                  </span>
                </span>
              </button>
            </li>
          ))}
        </ul>
      )}
      <Pager page={Math.min(page, pageCount)} pageCount={pageCount} onPage={onPage} />
    </>
  );
}

/**
 * The picker of the second image (task 172): the images of the index, listed with the same query as
 * the gallery and pre-filtered by the satellite, channel and region of the current image (the switch
 * lifts the filter). Choosing one returns it; cancelling returns nothing.
 */
export function ImagePicker({ open, api, base, onChoose, onCancel, title, intro }: ImagePickerProps) {
  const { t } = useI18n();
  const [restricted, setRestricted] = useState(true);
  const [page, setPage] = useState(1);
  const filterable = base.satellite !== null || base.channel !== null || base.region !== null;
  return (
    <Modal
      open={open}
      title={title ?? t('comparison.picker.title')}
      closeLabel={t('common.close')}
      onClose={onCancel}
      size="large"
      footer={<Button onClick={onCancel}>{t('common.cancel')}</Button>}
    >
      <div className="picker">
        <p className="gallery-selection-text">{intro ?? t('comparison.picker.intro')}</p>
        {filterable && (
          <Switch
            label={t('comparison.picker.same')}
            help={t('comparison.picker.sameHelp', {
              what: [base.satellite, base.channel === null ? null : t('gallery.channel', { channel: base.channel }), base.region]
                .filter((part): part is string => part !== null)
                .join(', '),
            })}
            checked={restricted}
            onChange={(event) => {
              setRestricted(event.target.checked);
              setPage(1);
            }}
          />
        )}
        <Choices api={api} base={base} restricted={restricted && filterable} page={page} onPage={setPage} onChoose={onChoose} />
      </div>
    </Modal>
  );
}
