// SPDX-License-Identifier: GPL-3.0-or-later

import { Play, RotateCcw } from 'lucide-react';

import { Button } from '../../components/Button';
import { Icon } from '../../components/Icon';
import { PauseIcon } from '../../components/PauseIcon';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { DASHBOARD_STYLES, DRAWN_STYLES, useOptionalPreferencesService, type DashboardStyle } from '../../shared/preferences';
import { usePageCommand } from '../../shared/pageCommands';
import { usePageData } from './data/PageData';
import { clockOf, useDayText } from './widgets/imageText';

/** The station name and whether the figures under it are live: the moment of the last snapshot of the monitor, in UTC. */
export function StationTitle({ name }: { readonly name: string | null }) {
  const { t } = useI18n();
  const day = useDayText();
  const { monitor, paused } = usePageData();
  const time = monitor.status === 'ready' ? monitor.snapshot.time : null;
  const state = monitor.status !== 'ready' ? (monitor.status === 'error' ? 'lost' : 'loading') : paused ? 'paused' : monitor.stale ? 'lost' : 'live';
  return (
    <div className="station-title">
      {/* The page is still called Dashboard for whoever moves by headings; the name of the station is what is read on the screen. */}
      <h1>
        <span className="visually-hidden">{name === null ? t('modules.dashboard') : `${t('modules.dashboard')}: `}</span>
        {name ?? '\u00a0'}
      </h1>
      <p data-state={state}>
        <span className="station-dot" aria-hidden="true" />
        {time === null
          ? t(state === 'loading' ? 'dashboardHeader.loading' : 'dashboardHeader.noAnswer')
          : t(`dashboardHeader.${state === 'loading' ? 'live' : state}`, { time: `${clockOf(time)}:${new Date(time).toISOString().slice(17, 19)}`, day: day(time) })}
      </p>
    </div>
  );
}

/**
 * The dashboard style, always in view: the operator changes it without opening the settings. It saves the same choice of the person as
 * *Appearance* and *Configuration → General*. A style this version does not draw is listed, disabled and marked.
 */
export function StyleChooser({ drawn }: { readonly drawn: DashboardStyle }) {
  const { t } = useI18n();
  const service = useOptionalPreferencesService();
  if (service === null) return null;
  return (
    <Select
      className="style-chooser"
      aria-label={t('preferences.dashboardStyle.label')}
      title={t('preferences.dashboardStyle.label')}
      value={drawn}
      onChange={(event) => {
        service.update({ dashboardStyle: event.target.value as DashboardStyle });
      }}
    >
      {DASHBOARD_STYLES.map((style) => (
        <option key={style} value={style} disabled={!DRAWN_STYLES.has(style)}>
          {DRAWN_STYLES.has(style) ? t(`preferences.dashboardStyle.value.${style}`) : t('preferences.comingSoon', { value: t(`preferences.dashboardStyle.value.${style}`) })}
        </option>
      ))}
    </Select>
  );
}

/** Stops the figures and the charts of the page where they are; the station goes on and *Resume* shows it again. */
export function PauseButton() {
  const { t } = useI18n();
  const { paused, setPaused } = usePageData();
  usePageCommand('pause', () => {
    setPaused(!paused);
  });
  return (
    <Button
      className="widgets-pause"
      onClick={() => {
        setPaused(!paused);
      }}
    >
      <Icon icon={paused ? Play : PauseIcon} />
      {paused ? t('charts.resume') : t('charts.pause')}
    </Button>
  );
}

/** The window every chart of the page shows, with the way back. */
export function ZoomNote() {
  const { t } = useI18n();
  const { zoom, setZoom } = usePageData();
  return (
    <div className="zoom-note" role="status">
      {zoom !== null && (
        <>
          <b>{t('dashboardHeader.zoomed', { from: clockOf(zoom[0] * 1000), to: clockOf(zoom[1] * 1000) })}</b>
          <Button
            onClick={() => {
              setZoom(null);
            }}
          >
            <Icon icon={RotateCcw} />
            {t('charts.zoom.reset')}
          </Button>
        </>
      )}
    </div>
  );
}
