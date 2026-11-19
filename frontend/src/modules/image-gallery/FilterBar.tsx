// SPDX-License-Identifier: GPL-3.0-or-later

import { SlidersHorizontal } from 'lucide-react';
import { useId, useState } from 'react';

import type { Facet, ProductStatus } from '../../api/types';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Chip } from '../../components/Chip';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Modal } from '../../components/Modal';
import { useProductTypeLabel } from '../../components/productType';
import { useI18n } from '../../i18n/useI18n';
import { DRAWER_QUERY, PHONE_QUERY, useMediaQuery } from '../../layout/useMediaQuery';
import type { FacetsState } from './useGallery';
import {
  activeFilterCount,
  type FilterKey,
  FILTER_KEYS,
  type GalleryFilters,
  MAX_VALUES,
  NO_FILTERS,
  STATUSES,
  validDay,
  validTime,
} from './galleryView';

/** The criteria that are listed with a count per value; the date and the time of day are ranges. */
interface FilterBarProps {
  readonly filters: GalleryFilters;
  readonly facets: FacetsState;
  readonly onChange: (filters: GalleryFilters) => void;
}

/** Name of a value as the person reads it: the status through the catalog, the rest as the index delivers it. */
function useValueLabel(): (key: FilterKey, value: string) => string {
  const { t } = useI18n();
  const typeLabel = useProductTypeLabel();
  return (key, value) => {
    if (key === 'status') return t(`gallery.status.${value as ProductStatus}`);
    return key === 'type' ? typeLabel(value) : value;
  };
}

function facetOf(state: FacetsState, key: FilterKey): Facet | null {
  return state.status === 'ready' ? (state.facets[key] ?? null) : null;
}

interface Option {
  readonly value: string;
  readonly count: number | null;
}

/** The values to offer: those of the facet, then the chosen ones the facet does not have (count 0). */
function optionsOf(key: FilterKey, facet: Facet | null, chosen: readonly string[]): readonly Option[] {
  const options = new Map<string, number | null>();
  for (const entry of facet?.values ?? []) options.set(entry.value, entry.count);
  if (key === 'status' && facet !== null) {
    // The fixed vocabulary is always offered once the facets are known, with the count the index gives.
    for (const status of STATUSES) if (!options.has(status)) options.set(status, 0);
  }
  for (const value of chosen) if (!options.has(value)) options.set(value, facet === null ? null : 0);
  return [...options].map(([value, count]) => ({ value, count })).sort((a, b) => a.value.localeCompare(b.value, 'en'));
}

function CriterionGroup({
  criterion,
  filters,
  facet,
  onChange,
}: {
  readonly criterion: FilterKey;
  readonly filters: GalleryFilters;
  readonly facet: Facet | null;
  readonly onChange: (filters: GalleryFilters) => void;
}) {
  const { t, formatNumber } = useI18n();
  const label = useValueLabel();
  const chosen: readonly string[] = filters[criterion];
  const options = optionsOf(criterion, facet, chosen);
  const name = t(`gallery.criteria.${criterion}`);
  const toggle = (value: string) => {
    const next = chosen.includes(value) ? chosen.filter((v) => v !== value) : [...chosen, value];
    if (next.length > MAX_VALUES) return;
    onChange({ ...filters, [criterion]: next });
  };
  return (
    <details className="filter-group" open={chosen.length > 0 ? true : undefined}>
      <summary className="filter-summary">
        <span>{name}</span>
        {chosen.length > 0 && <Badge tone="info">{t('gallery.filters.selected', { count: formatNumber(chosen.length) })}</Badge>}
      </summary>
      <fieldset className="filter-options">
        <legend className="visually-hidden">{name}</legend>
        {options.length === 0 && <p className="field-help">{t('gallery.filters.noValues')}</p>}
        {options.map((option) => (
          <label key={option.value} className="filter-option">
            <input
              type="checkbox"
              checked={chosen.includes(option.value)}
              disabled={!chosen.includes(option.value) && chosen.length >= MAX_VALUES}
              onChange={() => {
                toggle(option.value);
              }}
            />
            <span className="filter-option-label">{label(criterion, option.value)}</span>
            {option.count !== null && <span className="filter-count">{formatNumber(option.count)}</span>}
          </label>
        ))}
        {facet?.truncated === true && (
          <p className="field-help">{t('gallery.filters.moreValues', { count: formatNumber(options.length) })}</p>
        )}
      </fieldset>
    </details>
  );
}

/** A chip for each active filter, with its removal. */
function ActiveChips({ filters, onChange }: { readonly filters: GalleryFilters; readonly onChange: (filters: GalleryFilters) => void }) {
  const { t } = useI18n();
  const label = useValueLabel();
  const chips: { key: string; text: string; remove: () => void }[] = [];
  for (const criterion of FILTER_KEYS) {
    const name = t(`gallery.criteria.${criterion}`);
    for (const value of filters[criterion]) {
      chips.push({
        key: `${criterion}:${value}`,
        text: t('gallery.filters.chip', { criterion: name, value: label(criterion, value) }),
        remove: () => {
          onChange({ ...filters, [criterion]: (filters[criterion] as readonly string[]).filter((v) => v !== value) });
        },
      });
    }
  }
  const bounds = [
    ['from', 'chipDateFrom'],
    ['to', 'chipDateTo'],
    ['timeFrom', 'chipTimeFrom'],
    ['timeTo', 'chipTimeTo'],
  ] as const;
  for (const [key, text] of bounds) {
    const value = filters[key];
    if (value === null) continue;
    chips.push({
      key,
      text: t(`gallery.filters.${text}`, { value }),
      remove: () => {
        onChange({ ...filters, [key]: null });
      },
    });
  }
  if (chips.length === 0) return null;
  return (
    <ul className="filter-chips" aria-label={t('gallery.filters.active')}>
      {chips.map((chip) => (
        <li key={chip.key}>
          <Chip remove={{ label: t('gallery.filters.remove', { label: chip.text }), onRemove: chip.remove }}>{chip.text}</Chip>
        </li>
      ))}
      <li>
        <Button
          size="small"
          variant="ghost"
          onClick={() => {
            onChange(NO_FILTERS);
          }}
        >
          {t('gallery.filters.clear')}
        </Button>
      </li>
    </ul>
  );
}

/**
 * The filter bar of the Image Gallery (task 092): a multi-select for each of satellite, channel,
 * region, product type, format and reception status (the values and counts come from the index), a
 * date range and a time-of-day range in UTC, the active filters as removable chips and "clear all".
 * Below 880 px the criteria are in a panel opened by a button that shows the number of active filters;
 * below 560 px (a phone, task 225) the same button opens them in a modal dialog instead. The chips stay
 * visible.
 */
export function FilterBar({ filters, facets, onChange }: FilterBarProps) {
  const { t, formatNumber } = useI18n();
  const narrow = useMediaQuery(DRAWER_QUERY);
  const phone = useMediaQuery(PHONE_QUERY);
  const [open, setOpen] = useState(false);
  const panelId = useId();
  const count = activeFilterCount(filters);
  const earliest = facets.status === 'ready' ? facets.facets.earliest?.slice(0, 10) : undefined;
  const latest = facets.status === 'ready' ? facets.facets.latest?.slice(0, 10) : undefined;
  const collapsed = narrow && !open && !phone;
  const day = (key: 'from' | 'to') => (
    <Field label={t(key === 'from' ? 'gallery.filters.dateFrom' : 'gallery.filters.dateTo')}>
      {(control) => (
        <Input
          {...control}
          type="date"
          value={filters[key] ?? ''}
          {...(earliest !== undefined && { min: earliest })}
          {...(latest !== undefined && { max: latest })}
          onChange={(event) => {
            const value = event.target.value;
            if (value === '') onChange({ ...filters, [key]: null });
            else if (validDay(value) !== null) onChange({ ...filters, [key]: value });
          }}
        />
      )}
    </Field>
  );
  const time = (key: 'timeFrom' | 'timeTo') => (
    <Field label={t(key === 'timeFrom' ? 'gallery.filters.timeFrom' : 'gallery.filters.timeTo')}>
      {(control) => (
        <Input
          {...control}
          type="time"
          value={filters[key] ?? ''}
          onChange={(event) => {
            const value = event.target.value;
            if (value === '') onChange({ ...filters, [key]: null });
            else if (validTime(value) !== null) onChange({ ...filters, [key]: value });
          }}
        />
      )}
    </Field>
  );
  const panel = (
      <div id={panelId} className="filter-panel" hidden={collapsed} aria-busy={facets.status === 'loading'}>
        {facets.status === 'error' && <p className="field-help">{t('gallery.filters.unavailable')}</p>}
        <div className="filter-groups">
          {FILTER_KEYS.map((criterion) => (
            <CriterionGroup
              key={criterion}
              criterion={criterion}
              filters={filters}
              facet={facetOf(facets, criterion)}
              onChange={onChange}
            />
          ))}
        </div>
        <div className="filter-ranges">
          <div className="filter-range">
            {day('from')}
            {day('to')}
            <p className="field-help">{t('gallery.filters.dateHelp')}</p>
          </div>
          <div className="filter-range">
            {time('timeFrom')}
            {time('timeTo')}
            <p className="field-help">{t('gallery.filters.timeHelp')}</p>
          </div>
        </div>
      </div>
  );
  return (
    <section className="filter-bar" aria-label={t('gallery.filters.label')}>
      {narrow && (
        <Button
          variant="secondary"
          aria-expanded={open}
          aria-controls={panelId}
          onClick={() => {
            setOpen((value) => !value);
          }}
        >
          <Icon icon={SlidersHorizontal} />
          {t('gallery.filters.show', { count: formatNumber(count) })}
        </Button>
      )}
      {phone ? (
        <Modal
          open={open}
          title={t('gallery.filters.label')}
          closeLabel={t('common.close')}
          onClose={() => {
            setOpen(false);
          }}
          footer={
            <Button
              onClick={() => {
                setOpen(false);
              }}
            >
              {t('common.close')}
            </Button>
          }
        >
          {panel}
        </Modal>
      ) : (
        panel
      )}
      <ActiveChips filters={filters} onChange={onChange} />
    </section>
  );
}
