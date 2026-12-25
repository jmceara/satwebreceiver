// SPDX-License-Identifier: GPL-3.0-or-later

import { Play, RotateCcw, ZoomIn, ZoomOut } from 'lucide-react';
import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { PauseIcon } from '../../components/PauseIcon';
import { useI18n } from '../../i18n/useI18n';
import { usePageCommand } from '../../shared/pageCommands';
import type { DashboardStyle } from '../../shared/preferences';
import type { PageSettings } from '../../shared/widgets/types';
import { usePageData } from './data/PageData';
import { MIN_WINDOW_S, zoomedBy } from './data/zoomWindow';
import { useWhole } from './RangeBrush';
import { StyleChooser } from './StoryBar';
import { useDayText } from './widgets/imageText';

/** The moment of the figures, and the choice of style, beside the title of the page. */
export function MissionTitle({ drawn }: { readonly drawn: DashboardStyle }) {
  const { t } = useI18n();
  const day = useDayText();
  const { monitor } = usePageData();
  const time = monitor.status === 'ready' ? monitor.snapshot.time : null;
  return (
    <>
      <h1>{t('modules.dashboard')}</h1>
      <p className="mission-stamp">{time === null ? '\u00a0' : t('mission.stamp', { day: day(time), year: new Date(time).getUTCFullYear().toString(), time: new Date(time).toISOString().slice(11, 19) })}</p>
      <StyleChooser drawn={drawn} />
    </>
  );
}

/** *Pause*, whether the figures are live, and the zoom that every chart of the page follows. */
export function MissionControls({ settings }: { readonly settings: PageSettings }) {
  const { t } = useI18n();
  const { monitor, paused, setPaused, zoom, setZoom } = usePageData();
  const { whole, range } = useWhole(settings);
  const lost = monitor.status === 'error' || (monitor.status === 'ready' && monitor.stale);
  usePageCommand('pause', () => {
    setPaused(!paused);
  });
  const zoomBy = (factor: number) => {
    if (whole !== null) setZoom(zoomedBy(factor, zoom, whole), range);
  };
  return (
    <>
      <Button
        className="widgets-pause"
        onClick={() => {
          setPaused(!paused);
        }}
      >
        <Icon icon={paused ? Play : PauseIcon} />
        {t(paused ? 'charts.resume' : 'charts.pause')}
      </Button>
      <span className="mission-live" role="status">
        <span className="live-dot" data-lost={lost || undefined} data-paused={paused || undefined} aria-hidden="true" />
        {t(paused ? 'mission.paused' : lost ? 'analytics.lost' : 'mission.live')}
      </span>
      <div className="mission-zoom" role="group" aria-label={t('mission.zoomLabel')}>
        {zoom !== null && (
          <Button
            onClick={() => {
              setZoom(null);
            }}
          >
            <Icon icon={RotateCcw} />
            {t('charts.zoom.reset')}
          </Button>
        )}
        <Button
          aria-label={t('charts.zoom.in')}
          title={t('charts.zoom.in')}
          disabled={whole === null || (zoom !== null && zoom[1] - zoom[0] <= MIN_WINDOW_S)}
          onClick={() => {
            zoomBy(0.5);
          }}
        >
          <Icon icon={ZoomIn} />
        </Button>
        <Button
          aria-label={t('charts.zoom.out')}
          title={t('charts.zoom.out')}
          disabled={zoom === null}
          onClick={() => {
            zoomBy(2);
          }}
        >
          <Icon icon={ZoomOut} />
        </Button>
      </div>
    </>
  );
}
