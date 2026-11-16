// SPDX-License-Identifier: GPL-3.0-or-later

import { GROUP_KEYS, type GroupKey, SORT_KEYS, type SortKey } from '../../api/types';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { defaultOrder, type Organization } from './galleryView';

/**
 * Sort and grouping of the gallery (task 092): the sort key and its order, and the criterion the grid
 * is grouped by. Both are applied by the server; the order of the groups follows the criterion (the
 * newest day first for the date).
 */
export function OrganizeControls({
  organization,
  onChange,
}: {
  readonly organization: Organization;
  readonly onChange: (organization: Organization) => void;
}) {
  const { t } = useI18n();
  const byTime = organization.sort === 'time';
  return (
    <div className="gallery-organize" role="group" aria-label={t('gallery.organize.label')}>
      <label className="gallery-size">
        <span>{t('gallery.organize.sortBy')}</span>
        <Select
          value={organization.sort}
          onChange={(event) => {
            const sort = event.target.value as SortKey;
            onChange({ ...organization, sort, order: defaultOrder(sort) });
          }}
        >
          {SORT_KEYS.map((key) => (
            <option key={key} value={key}>
              {t(`gallery.organize.sort.${key}`)}
            </option>
          ))}
        </Select>
      </label>
      <label className="gallery-size">
        <span>{t('gallery.organize.order')}</span>
        <Select
          value={organization.order}
          onChange={(event) => {
            onChange({ ...organization, order: event.target.value === 'asc' ? 'asc' : 'desc' });
          }}
        >
          <option value="desc">{t(byTime ? 'gallery.organize.newest' : 'gallery.organize.descending')}</option>
          <option value="asc">{t(byTime ? 'gallery.organize.oldest' : 'gallery.organize.ascending')}</option>
        </Select>
      </label>
      <label className="gallery-size">
        <span>{t('gallery.organize.groupBy')}</span>
        <Select
          value={organization.group ?? 'none'}
          onChange={(event) => {
            const value = event.target.value;
            onChange({ ...organization, group: value === 'none' ? null : (value as GroupKey) });
          }}
        >
          <option value="none">{t('gallery.organize.noGroup')}</option>
          {GROUP_KEYS.map((key) => (
            <option key={key} value={key}>
              {t(`gallery.organize.group.${key}`)}
            </option>
          ))}
        </Select>
      </label>
    </div>
  );
}
