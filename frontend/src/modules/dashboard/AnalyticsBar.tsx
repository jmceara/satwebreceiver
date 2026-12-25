// SPDX-License-Identifier: GPL-3.0-or-later

import { ChartSpline, Play } from 'lucide-react';

import { canCompare, RANGE_SECONDS } from '../../api/metricsHistory';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { PauseIcon } from '../../components/PauseIcon';
import { useI18n } from '../../i18n/useI18n';
import { usePageCommand } from '../../shared/pageCommands';
import type { PageActions } from '../../shared/widgets/pageActions';
import type { DashboardStyle } from '../../shared/preferences';
import type { PageSettings } from '../../shared/widgets/types';
import { usePageData } from './data/PageData';
import { StyleChooser } from './StoryBar';
import { clockOf, useDayText } from './widgets/imageText';
import { DEFAULT_PAGE_RANGE } from '../../shared/widgets/pageSettings';

/** *Compare* and *Live* of style B (task 411): the previous period on every chart, and the figures held where they are. */
export function AnalyticsControls({ settings, actions }: { readonly settings: PageSettings; readonly actions: PageActions }) {
  const { t } = useI18n();
  const { monitor, paused, setPaused } = usePageData();
  const range = settings.range ?? DEFAULT_PAGE_RANGE;
  const possible = canCompare(range);
  const lost = monitor.status === 'error' || (monitor.status === 'ready' && monitor.stale);
  usePageCommand('pause', () => {
    setPaused(!paused);
  });
  return (
    <>
      <Button
        className="analytics-compare"
        aria-pressed={settings.compare === true && possible}
        disabled={!possible}
        title={t(possible ? 'charts.compare.label' : 'charts.compare.unavailable')}
        onClick={() => {
          actions.setCompare(settings.compare !== true);
        }}
      >
        <Icon icon={ChartSpline} />
        {t('analytics.compare')}
      </Button>
      <Button
        className="widgets-pause"
        aria-label={paused ? t('charts.resume') : `${t(lost ? 'analytics.lost' : 'analytics.live')}: ${t('charts.pause')}`}
        title={t(paused ? 'charts.resume' : 'charts.pause')}
        onClick={() => {
          setPaused(!paused);
        }}
      >
        {!paused && <span className="live-dot" data-lost={lost || undefined} aria-hidden="true" />}
        {t(paused ? 'charts.resume' : lost ? 'analytics.lost' : 'analytics.live')}
        <Icon icon={paused ? Play : PauseIcon} />
      </Button>
    </>
  );
}

/** The window the charts show, with the way back from a zoom, and the choice of style. */
export function AnalyticsStatus({ settings, drawn }: { readonly settings: PageSettings; readonly drawn: DashboardStyle }) {
  const { t } = useI18n();
  const day = useDayText();
  const { monitor, paused, zoom, setZoom } = usePageData();
  const now = monitor.status === 'ready' ? Date.parse(monitor.snapshot.time) : null;
  const window = zoom !== null ? [zoom[0] * 1000, zoom[1] * 1000] : now === null ? null : [now - RANGE_SECONDS[settings.range ?? DEFAULT_PAGE_RANGE] * 1000, now];
  const moment = (time: number) => `${day(time)} ${clockOf(time)}`;
  return (
    <div className="analytics-status">
      {window !== null && <span className="analytics-window">{t('analytics.window', { from: moment(window[0] ?? 0), to: moment(window[1] ?? 0) })}</span>}
      <span role="status">{zoom !== null ? <span className="visually-hidden">{t('dashboardHeader.zoomed', { from: clockOf(zoom[0] * 1000), to: clockOf(zoom[1] * 1000) })}</span> : paused ? <b>{t('analytics.paused')}</b> : null}</span>
      {zoom === null ? (
        <span className="analytics-hint">{t('analytics.dragHint')}</span>
      ) : (
        <button
          type="button"
          className="analytics-reset"
          onClick={() => {
            setZoom(null);
          }}
        >
          {t('charts.zoom.reset')}
        </button>
      )}
      <StyleChooser drawn={drawn} />
    </div>
  );
}
