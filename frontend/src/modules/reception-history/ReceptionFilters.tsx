// SPDX-License-Identifier: GPL-3.0-or-later

import { FilterX } from 'lucide-react';
import { useId } from 'react';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { activeFilterCount, END_FILTERS, PAGE_SIZES, type ReceptionView, validDay } from './receptionHistory';
import type { FacetsState } from './useReceptionHistory';

interface ReceptionFiltersProps {
  readonly view: ReceptionView;
  readonly facets: FacetsState;
  /** Called with the changed view; the page goes back to the first one. */
  readonly onChange: (view: ReceptionView) => void;
}

/** The values to offer: those the history has, then the chosen one when the history no longer does. */
function choices(known: readonly string[], chosen: string | null): readonly string[] {
  return chosen === null || known.includes(chosen) ? known : [...known, chosen].sort();
}

/**
 * The filters of the table: satellite, pipeline, how it ended and a range of UTC days, with the
 * page size. Each control is a labelled native control, so the keyboard and assistive technology
 * work as they do everywhere; a day that is not a real day is not applied.
 */
export function ReceptionFilters({ view, facets, onChange }: ReceptionFiltersProps) {
  const { t } = useI18n();
  const ids = useId();
  const satellites = choices(facets.status === 'ready' ? facets.facets.satellites : [], view.satellite);
  const pipelines = choices(facets.status === 'ready' ? facets.facets.pipelines : [], view.pipeline);
  const change = (changes: Partial<ReceptionView>) => {
    onChange({ ...view, ...changes, page: 1 });
  };
  const day = (value: string): string | null => (validDay(value) ? value : null);
  return (
    <div className="reception-toolbar" role="group" aria-label={t('receptionHistory.filters.label')}>
      <div className="reception-filter">
        <label htmlFor={`${ids}-satellite`}>{t('receptionHistory.filters.satellite')}</label>
        <Select
          id={`${ids}-satellite`}
          value={view.satellite ?? ''}
          onChange={(event) => {
            change({ satellite: event.target.value === '' ? null : event.target.value });
          }}
        >
          <option value="">{t('receptionHistory.filters.any')}</option>
          {satellites.map((value) => (
            <option key={value} value={value}>
              {value}
            </option>
          ))}
        </Select>
      </div>
      <div className="reception-filter">
        <label htmlFor={`${ids}-pipeline`}>{t('receptionHistory.filters.pipeline')}</label>
        <Select
          id={`${ids}-pipeline`}
          value={view.pipeline ?? ''}
          onChange={(event) => {
            change({ pipeline: event.target.value === '' ? null : event.target.value });
          }}
        >
          <option value="">{t('receptionHistory.filters.any')}</option>
          {pipelines.map((value) => (
            <option key={value} value={value}>
              {value}
            </option>
          ))}
        </Select>
      </div>
      <div className="reception-filter">
        <label htmlFor={`${ids}-end`}>{t('receptionHistory.filters.end')}</label>
        <Select
          id={`${ids}-end`}
          value={view.end ?? ''}
          onChange={(event) => {
            change({ end: END_FILTERS.find((value) => value === event.target.value) ?? null });
          }}
        >
          <option value="">{t('receptionHistory.filters.any')}</option>
          {END_FILTERS.map((value) => (
            <option key={value} value={value}>
              {t(`receptionHistory.end.${value}`)}
            </option>
          ))}
        </Select>
      </div>
      <div className="reception-filter">
        <label htmlFor={`${ids}-from`}>{t('receptionHistory.filters.from')}</label>
        <Input
          id={`${ids}-from`}
          type="date"
          value={view.from ?? ''}
          max={view.to ?? undefined}
          onChange={(event) => {
            change({ from: day(event.target.value) });
          }}
        />
      </div>
      <div className="reception-filter">
        <label htmlFor={`${ids}-to`}>{t('receptionHistory.filters.to')}</label>
        <Input
          id={`${ids}-to`}
          type="date"
          value={view.to ?? ''}
          min={view.from ?? undefined}
          onChange={(event) => {
            change({ to: day(event.target.value) });
          }}
        />
      </div>
      <div className="reception-filter">
        <label htmlFor={`${ids}-size`}>{t('receptionHistory.filters.pageSize')}</label>
        <Select
          id={`${ids}-size`}
          value={String(view.size)}
          onChange={(event) => {
            change({ size: Number(event.target.value) });
          }}
        >
          {PAGE_SIZES.map((size) => (
            <option key={size} value={String(size)}>
              {String(size)}
            </option>
          ))}
        </Select>
      </div>
      <Button
        variant="ghost"
        size="small"
        disabled={activeFilterCount(view) === 0}
        onClick={() => {
          change({ satellite: null, pipeline: null, end: null, from: null, to: null });
        }}
      >
        <Icon icon={FilterX} />
        {t('receptionHistory.filters.clear')}
      </Button>
    </div>
  );
}
