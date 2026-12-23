// SPDX-License-Identifier: GPL-3.0-or-later

import { ChevronFirst, ChevronLast, ChevronLeft, ChevronRight } from 'lucide-react';
import { useId, useState } from 'react';

import { IconButton } from '../../components/IconButton';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PAGE_SIZES } from './filterTree';

interface PageControlsProps {
  readonly page: number;
  readonly size: number;
  /** The number of pages, or `null` when the total was not counted. */
  readonly pageCount: number | null;
  readonly hasMore: boolean;
  /** The deepest page the API serves; past it the export is the way. */
  readonly lastReachable: number;
  readonly onPage: (page: number) => void;
  readonly onSize: (size: number) => void;
}

/**
 * First, previous, next and last page, a box to go to a page and the page size (task 379). With no
 * counted total the last page and the page count are not known: *last* is off and *next* follows
 * `hasMore`; a page past the depth the API serves is not offered.
 */
export function PageControls({ page, size, pageCount, hasMore, lastReachable, onPage, onSize }: PageControlsProps) {
  const { t, formatNumber } = useI18n();
  const ids = useId();
  const [typed, setTyped] = useState<{ readonly of: number; readonly text: string } | null>(null);
  const boxText = typed !== null && typed.of === page ? typed.text : String(page);
  const last = pageCount === null ? null : Math.min(pageCount, lastReachable);
  const canNext = (pageCount === null ? hasMore : page < pageCount) && page < lastReachable;
  const go = (value: number) => {
    const max = last ?? lastReachable;
    if (Number.isInteger(value) && value >= 1 && value <= max && value !== page) onPage(value);
    setTyped(null);
  };
  return (
    <div className="ts-pager" role="group" aria-label={t('textSearch.pager.label')}>
      <label htmlFor={`${ids}-size`}>{t('textSearch.pager.size')}</label>
      <Select
        id={`${ids}-size`}
        value={String(size)}
        onChange={(event) => {
          onSize(Number(event.target.value));
        }}
      >
        {PAGE_SIZES.map((value) => (
          <option key={value} value={value}>
            {formatNumber(value)}
          </option>
        ))}
      </Select>
      <IconButton label={t('textSearch.pager.first')} disabled={page <= 1} onClick={() => { onPage(1); }}>
        <Icon icon={ChevronFirst} />
      </IconButton>
      <IconButton label={t('textSearch.pager.previous')} disabled={page <= 1} onClick={() => { onPage(page - 1); }}>
        <Icon icon={ChevronLeft} />
      </IconButton>
      <form
        className="ts-page-box"
        onSubmit={(event) => {
          event.preventDefault();
          go(Number(boxText));
        }}
      >
        <label htmlFor={`${ids}-page`}>{t('textSearch.pager.page')}</label>
        <Input
          id={`${ids}-page`}
          inputMode="numeric"
          value={boxText}
          size={5}
          onChange={(event) => {
            setTyped({ of: page, text: event.target.value });
          }}
          onBlur={() => {
            setTyped(null);
          }}
        />
        <span>{pageCount === null ? '' : t('textSearch.pager.of', { total: formatNumber(pageCount) })}</span>
      </form>
      <IconButton label={t('textSearch.pager.next')} disabled={!canNext} onClick={() => { onPage(page + 1); }}>
        <Icon icon={ChevronRight} />
      </IconButton>
      <IconButton
        label={t('textSearch.pager.last')}
        disabled={last === null || page >= last}
        onClick={() => {
          if (last !== null) onPage(last);
        }}
      >
        <Icon icon={ChevronLast} />
      </IconButton>
    </div>
  );
}
