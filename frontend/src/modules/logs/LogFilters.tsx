// SPDX-License-Identifier: GPL-3.0-or-later

import { FilterX } from 'lucide-react';
import { useEffect, useId, useState } from 'react';

import { LOGS_MAX_TEXT } from '../../api/logs';
import { LOG_CATEGORIES, LOG_LEVELS, type LogCategory } from '../../api/types';
import { Button } from '../../components/Button';
import { cx } from '../../components/cx';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { activeFilterCount, EMPTY_VIEW, type LogView, SEARCH_DELAY_MS } from './logsModel';

interface LogFiltersProps {
  readonly view: LogView;
  readonly onChange: (view: LogView) => void;
  /** The range of the history; absent in the live view. */
  readonly range?: {
    readonly from: string;
    readonly to: string;
    readonly onChange: (range: { readonly from: string; readonly to: string }) => void;
  };
  /** Categories the reader may not see are not offered. */
  readonly hidden?: readonly LogCategory[];
}

/**
 * The filters both views share: categories (toggle buttons), the least severe level, words to
 * search (applied a moment after the last keystroke) and, for the history, a range of UTC times.
 */
export function LogFilters({ view, onChange, range, hidden = [] }: LogFiltersProps) {
  const { t } = useI18n();
  const ids = useId();
  const [text, setText] = useState(view.text);
  // The box follows the view when the view changes from outside (the filters were cleared).
  const [seen, setSeen] = useState(view.text);
  if (view.text !== seen) {
    setSeen(view.text);
    setText(view.text);
  }
  useEffect(() => {
    if (text === view.text) return undefined;
    const timer = window.setTimeout(() => {
      onChange({ ...view, text });
    }, SEARCH_DELAY_MS);
    return () => {
      window.clearTimeout(timer);
    };
  }, [text, view, onChange]);

  const toggle = (category: LogCategory) => {
    const has = view.categories.includes(category);
    onChange({
      ...view,
      categories: has ? view.categories.filter((c) => c !== category) : [...view.categories, category],
    });
  };
  const offered = LOG_CATEGORIES.filter((category) => !hidden.includes(category));
  const filtered = activeFilterCount(view) > 0 || (range !== undefined && (range.from !== '' || range.to !== ''));
  return (
    <div className="logs-filters" role="group" aria-label={t('logs.filters.label')}>
      <fieldset className="logs-categories">
        <legend>{t('logs.filters.categories')}</legend>
        {offered.map((category) => (
          <button
            key={category}
            type="button"
            className={cx('logs-category', view.categories.includes(category) && 'selected')}
            aria-pressed={view.categories.includes(category)}
            onClick={() => {
              toggle(category);
            }}
          >
            {category}
          </button>
        ))}
      </fieldset>
      <div className="logs-filter-row">
        <div className="logs-filter">
          <label htmlFor={`${ids}-level`}>{t('logs.filters.level')}</label>
          <Select
            id={`${ids}-level`}
            value={view.level ?? ''}
            onChange={(event) => {
              const level = LOG_LEVELS.find((value) => value === event.target.value) ?? null;
              onChange({ ...view, level });
            }}
          >
            <option value="">{t('logs.filters.anyLevel')}</option>
            {LOG_LEVELS.map((level) => (
              <option key={level} value={level}>
                {t(`logs.level.${level}`)}
              </option>
            ))}
          </Select>
        </div>
        <div className="logs-filter logs-search">
          <label htmlFor={`${ids}-text`}>{t('logs.filters.search')}</label>
          <Input
            id={`${ids}-text`}
            type="search"
            value={text}
            maxLength={LOGS_MAX_TEXT}
            aria-describedby={`${ids}-text-help`}
            onChange={(event) => {
              setText(event.target.value);
            }}
          />
          <span className="logs-help" id={`${ids}-text-help`}>
            {t('logs.filters.searchHelp')}
          </span>
        </div>
        {range !== undefined && (
          <>
            <div className="logs-filter">
              <label htmlFor={`${ids}-from`}>{t('logs.filters.from')}</label>
              <Input
                id={`${ids}-from`}
                type="datetime-local"
                value={range.from}
                max={range.to === '' ? undefined : range.to}
                onChange={(event) => {
                  range.onChange({ from: event.target.value, to: range.to });
                }}
              />
            </div>
            <div className="logs-filter">
              <label htmlFor={`${ids}-to`}>{t('logs.filters.to')}</label>
              <Input
                id={`${ids}-to`}
                type="datetime-local"
                value={range.to}
                min={range.from === '' ? undefined : range.from}
                onChange={(event) => {
                  range.onChange({ from: range.from, to: event.target.value });
                }}
              />
            </div>
          </>
        )}
        <Button
          variant="ghost"
          size="small"
          disabled={!filtered}
          onClick={() => {
            onChange(EMPTY_VIEW);
            range?.onChange({ from: '', to: '' });
          }}
        >
          <Icon icon={FilterX} />
          {t('logs.filters.clear')}
        </Button>
      </div>
    </div>
  );
}
