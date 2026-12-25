// SPDX-License-Identifier: GPL-3.0-or-later

import { Check, ChevronRight, List, Plus, Search } from 'lucide-react';
import { useId, useMemo, useRef, useState } from 'react';

import { Button } from '../../../components/Button';
import { Icon } from '../../../components/Icon';
import { Input } from '../../../components/Input';
import { useI18n } from '../../../i18n/useI18n';
import { thresholdState } from '../../../shared/charts/historyModel';
import { usePageCommand } from '../../../shared/pageCommands';
import { useDashboardLook } from '../../../shared/widgets/look';
import { usePageActions } from '../../../shared/widgets/pageActions';
import { usePageData } from '../data/PageData';
import { FIGURE_GROUPS, useFigures } from './figures';
import { liveValueOf } from './NumberCardWidget';
import { useReceiver } from './useReceiver';

/**
 * *All metrics* (tasks 409 and 424, look of the approved mockup): a closed row at the end of the page that opens to every figure of
 * the station in four groups, with a search. A figure the station keeps a history of can be added to the dashboard as a number
 * card.
 */
export default function AllMetricsWidget() {
  const { t } = useI18n();
  const look = useDashboardLook();
  const analytics = look === 'analytics';
  const mission = look === 'mission';
  const [open, setOpen] = useState(false);
  const [search, setSearch] = useState('');
  const panelId = useId();
  const root = useRef<HTMLDivElement>(null);
  // A measurement chosen in *Search everything*.
  usePageCommand('metric', (command) => {
    setOpen(true);
    setSearch(command.search);
    root.current?.scrollIntoView({ block: 'start' });
  });
  const { monitor, catalogue } = usePageData();
  const actions = usePageActions();
  const receiver = useReceiver().data;
  const measurements = monitor.status === 'ready' ? monitor.snapshot.measurements : null;
  const groups = useFigures(measurements, receiver?.device, receiver?.status ?? null);
  const kept = useMemo(() => new Set(catalogue.status === 'ready' ? catalogue.list.series.map((entry) => entry.name) : []), [catalogue]);

  const needle = search.trim().toLowerCase();
  const total = [...groups.values()].reduce((sum, rows) => sum + rows.length, 0);
  const shown = FIGURE_GROUPS.map((group) => {
    const title = t(`allMetrics.group.${group}`);
    const rows = (groups.get(group) ?? []).filter((row) => needle === '' || `${row.label} ${title} ${row.value} ${row.name}`.toLowerCase().includes(needle));
    return { group, title, rows };
  }).filter((entry) => entry.rows.length > 0);
  // One long group starts the second column. Two of them would make a third column, outside the page.
  const long = shown.filter(({ rows }) => rows.length > 18);
  const count = shown.reduce((sum, entry) => sum + entry.rows.length, 0);

  const searchBox = (
    <Input
      type="search"
      aria-label={t('allMetrics.search')}
      placeholder={t(analytics || mission ? 'analytics.searchMetrics' : 'allMetrics.placeholder')}
      value={search}
      spellCheck={false}
      autoCapitalize="none"
      autoComplete="off"
      onChange={(event) => {
        setSearch(event.target.value);
        if (event.target.value.trim() !== '') setOpen(true);
      }}
    />
  );

  const countText =
    needle !== '' && open
      ? t('allMetrics.shown', { shown: count, total })
      : measurements === null
        ? ''
        : t('allMetrics.figures', { count: total, groups: FIGURE_GROUPS.filter((group) => (groups.get(group)?.length ?? 0) > 0).length });
  return (
    <div className="metrics-fold" ref={root}>
      {mission ? (
        <>
          <h3>{t('widgets.types.allMetrics.title')}</h3>
          <p className="metrics-about">{t('mission.metricsAbout')}</p>
          <div className="metrics-row">
            <div className="metrics-search">
              <Icon icon={Search} />
              {searchBox}
            </div>
            <Button
              aria-expanded={open}
              aria-controls={panelId}
              onClick={() => {
                setOpen(!open);
              }}
            >
              <Icon icon={List} />
              {t(open ? 'mission.hideAll' : 'mission.showAll')}
            </Button>
            <span className="metrics-fold-count">{countText}</span>
          </div>
        </>
      ) : (
      <h3>
        <button
          type="button"
          aria-expanded={open}
          aria-controls={panelId}
          onClick={() => {
            setOpen(!open);
          }}
        >
          <Icon icon={ChevronRight} />
          <span className="metrics-fold-title">{t('widgets.types.allMetrics.title')}</span>
          <span className="metrics-fold-count">{countText}</span>
        </button>
      </h3>
      )}
      {analytics && (
        <div className="metrics-search">
          <Icon icon={Search} />
          {searchBox}
        </div>
      )}
      <div id={panelId} className="metrics-fold-panel" hidden={!open}>
        {open && (
          <>
            {!analytics && !mission && searchBox}
            <p className="visually-hidden" role="status">
              {needle === '' ? '' : t('allMetrics.shown', { shown: count, total })}
            </p>
            <div className="figures">
              {shown.length === 0 && <p className="figures-none">{t('allMetrics.noMatch')}</p>}
              {shown.map(({ group, title, rows }) => (
                <section key={group} data-long={long.length === 1 && long[0]?.group === group ? true : undefined}>
                  <h4>{title}</h4>
                  <table>
                    <thead className="visually-hidden">
                      <tr>
                        <th scope="col">{t('allMetrics.name')}</th>
                        <th scope="col">{t('allMetrics.value')}</th>
                        <th scope="col">{t('allMetrics.add')}</th>
                      </tr>
                    </thead>
                    <tbody>
                      {rows.map((row) => {
                        const pinned = actions?.pinnedSeries.has(row.name) ?? false;
                        const label = t(pinned ? 'allMetrics.unpinNamed' : 'allMetrics.pinNamed', { name: row.label });
                        const entry = monitor.status === 'ready' ? monitor.measurement(row.name) : undefined;
                        const state = entry === undefined ? null : thresholdState(liveValueOf(entry), entry.thresholds ?? null);
                        return (
                          <tr key={row.name}>
                            <th scope="row">{row.label}</th>
                            <td>
                              {row.value}
                              {(state === 'warning' || state === 'error') && (
                                <span className="figures-state" data-state={state}>
                                  {' '}
                                  {t(state === 'error' ? 'cards.state.error' : 'cards.state.warning')}
                                </span>
                              )}
                            </td>
                            <td>
                              {actions !== null && kept.has(row.name) && (
                                <button
                                  type="button"
                                  className="figures-add"
                                  aria-pressed={pinned}
                                  aria-label={label}
                                  title={label}
                                  onClick={() => {
                                    if (pinned) actions.unpinSeries(row.name);
                                    else actions.pinSeries(row.name);
                                  }}
                                >
                                  <Icon icon={pinned ? Check : Plus} />
                                </button>
                              )}
                            </td>
                          </tr>
                        );
                      })}
                    </tbody>
                  </table>
                </section>
              ))}
            </div>
          </>
        )}
      </div>
    </div>
  );
}
