// SPDX-License-Identifier: GPL-3.0-or-later

import { useId } from 'react';
import type { To } from 'react-router';

import type { GroupKey, ProductGroups, ProductItem, ProductStatus } from '../../api/types';
import type { ExportApi } from '../../components/ExportMenu';
import { useProductTypeLabel } from '../../components/productType';
import { type CardSelection, ThumbnailCard } from '../../components/ThumbnailCard';
import { useI18n } from '../../i18n/useI18n';

/** The value of `item` for the criterion a list is grouped by (`null` where it is unknown). */
export function groupValueOf(item: ProductItem, by: GroupKey): string | null {
  switch (by) {
    case 'date':
      return item.time.slice(0, 10);
    case 'satellite':
      return item.satellite;
    case 'channel':
      return item.channel;
    case 'region':
      return item.region;
    case 'type':
      return item.productType;
    case 'format':
      return item.format;
    case 'status':
      return item.status;
    case 'rule':
      return item.rule ?? null;
  }
}

/** Runs of consecutive items that share a group value, in the order of the page. */
export function runsOf(items: readonly ProductItem[], by: GroupKey): readonly { value: string | null; items: readonly ProductItem[] }[] {
  const runs: { value: string | null; items: ProductItem[] }[] = [];
  for (const item of items) {
    const value = groupValueOf(item, by);
    const last = runs[runs.length - 1];
    if (last !== undefined && last.value === value) last.items.push(item);
    else runs.push({ value, items: [item] });
  }
  return runs;
}

function Heading({ id, by, value, count }: { readonly id: string; readonly by: GroupKey; readonly value: string | null; readonly count: number | undefined }) {
  const { t, formatNumber } = useI18n();
  const typeLabel = useProductTypeLabel();
  let text: string;
  if (value === null) text = t('gallery.group.unknown');
  else if (by === 'status') text = t(`gallery.status.${value as ProductStatus}`);
  else if (by === 'channel') text = t('gallery.channel', { channel: value });
  else if (by === 'date') text = `${value} UTC`;
  else if (by === 'type') text = typeLabel(value);
  else text = value;
  return (
    <h2 className="group-heading" id={id}>
      <span>{text}</span>
      {count !== undefined && <span className="group-count">{t('gallery.group.count', { count: formatNumber(count) })}</span>}
    </h2>
  );
}

/**
 * The grid of a grouped list: one header per group with its value and the number of images it holds
 * in the whole listing (the count comes from the server, not from this page), then its thumbnails. A
 * group that continues from the previous page, or goes on to the next, shows its header again.
 */
export function GroupedGrid({
  items,
  groups,
  link,
  busy,
  channelName,
  exportApi,
  selection,
}: {
  readonly items: readonly ProductItem[];
  readonly groups: ProductGroups;
  readonly link: (product: ProductItem) => To;
  readonly busy: boolean;
  /** The short name of the channel of a product from the catalog, when it has one. */
  readonly channelName?: ((product: ProductItem) => string | null) | undefined;
  /** The download menu of each card (task 095). */
  readonly exportApi?: ExportApi | undefined;
  /** The selection of each card for the comparison (task 172), in selection mode. */
  readonly selection?: ((product: ProductItem) => CardSelection) | undefined;
}) {
  const prefix = useId();
  const runs = runsOf(items, groups.by);
  return (
    <div className="group-sections" aria-busy={busy}>
      {runs.map((run, index) => {
        const id = `${prefix}-${String(index)}`;
        const count = groups.items.find((group) => group.value === run.value)?.count;
        return (
          <section key={`${run.value ?? ''}:${run.items[0]?.id ?? ''}`} className="group-section" aria-labelledby={id}>
            <Heading id={id} by={groups.by} value={run.value} count={count} />
            <ul className="thumb-grid" aria-labelledby={id}>
              {run.items.map((product) => (
                <ThumbnailCard key={product.id} product={product} to={link(product)} channelName={channelName?.(product) ?? null} exportApi={exportApi} selection={selection?.(product)} />
              ))}
            </ul>
          </section>
        );
      })}
    </div>
  );
}
