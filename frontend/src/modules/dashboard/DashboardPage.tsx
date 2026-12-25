// SPDX-License-Identifier: GPL-3.0-or-later

import { lazy, Suspense, useCallback, useMemo } from 'react';

import { api, socket } from '../../api';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { drawnStyle } from '../../shared/preferences';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useRequest } from '../../api/useRequest';
import { useEffectiveDashboardStyle } from '../../shared/widgets/useDashboardStore';
import type { ProcessingServices } from './ProcessingBlock';
import { AnalyticsControls, AnalyticsStatus } from './AnalyticsBar';
import { ChainTitle } from './ChainBar';
import { MissionControls, MissionTitle } from './MissionBar';
import { HealthHeader } from './HealthHeader';
import { RangeBrush } from './RangeBrush';
import { PauseButton, StationTitle, StyleChooser, ZoomNote } from './StoryBar';
import { APPLICATION_RECOVERY, RecoveryNotice } from './RecoveryNotice';
import type { SdrBlockServices } from './SdrBlock';
import type { RecoveryApi } from '../../api/recovery';
import type { MonitorServices } from './useMonitor';
import type { DashboardServices } from './useSystemOverview';
import type { DashboardStyleDefinition, PageSettings } from '../../shared/widgets/types';
import { WIDGET_REGISTRY } from './catalogue';
import { DASHBOARD_STYLES_DATA } from './styles';
import { PageDataProvider, usePageData, type PageDataServices } from './data/PageData';
import { WidgetServicesContext, type ContentServices, type WidgetServices } from './widgets/services';

/** The engine, with the edit mode and the picker, is a chunk of its own (ADR-044, budgets). */
const DashboardEngine = lazy(() => import('../../shared/widgets/DashboardEngine').then((module) => ({ default: module.DashboardEngine })));

const APPLICATION_SERVICES: DashboardServices = { api, socket };
const APPLICATION_MONITOR: MonitorServices = { api, socket };
const APPLICATION_SDR: SdrBlockServices = { api, socket };
const APPLICATION_CONTENT: ContentServices = { api, socket };

/** The engine with the row of the story above the grid: the station, the choice of style, the range, *Pause* and *Edit*. */
function StoryEngine({ style, name }: { readonly style: DashboardStyleDefinition; readonly name: string | null }) {
  const { setZoom } = usePageData();
  const lead = (
    <>
      <StationTitle name={name} />
    </>
  );
  return (
    <Suspense
      fallback={
        <>
          <div className="widgets-toolbar widgets-bar">{lead}</div>
          <LoadingIndicator />
        </>
      }
    >
      <DashboardEngine
        style={style}
        registry={WIDGET_REGISTRY}
        lead={lead}
        controls={<PauseButton />}
        note={<ZoomNote />}
        onRange={() => {
          setZoom(null);
        }}
      />
    </Suspense>
  );
}

/** Style B (task 411): the health of the station above every page, then the pages and the controls in one row. */
function AnalyticsEngine({ style }: { readonly style: DashboardStyleDefinition }) {
  const { setZoom } = usePageData();
  return (
    <Suspense fallback={<LoadingIndicator />}>
      <DashboardEngine
        style={style}
        registry={WIDGET_REGISTRY}
        header={(open) => <HealthHeader open={open} />}
        controls={(settings, actions) => <AnalyticsControls settings={settings} actions={actions} />}
        note={(settings) => <AnalyticsStatus settings={settings}/>}
        onRange={() => {
          setZoom(null);
        }}
      />
    </Suspense>
  );
}

/** Style C (task 414): the state of the reception in a sentence and the controls in one row, then the chain and what explains it. */
function ChainEngine({ style }: { readonly style: DashboardStyleDefinition }) {
  const { setZoom } = usePageData();
  const lead = <ChainTitle />;
  return (
    <Suspense
      fallback={
        <>
          <div className="widgets-toolbar chain-bar">{lead}</div>
          <LoadingIndicator />
        </>
      }
    >
      <DashboardEngine
        style={style}
        registry={WIDGET_REGISTRY}
        lead={lead}
        controls={<PauseButton />}
        onRange={() => {
          setZoom(null);
        }}
      />
    </Suspense>
  );
}

function MissionNote({ settings }: { readonly settings: PageSettings }) {
  const { t } = useI18n();
  return <RangeBrush settings={settings} text={t('mission.overview')} />;
}

/** Style A (task 412): the title, the status and the key figures, then the range and the zoom every chart follows. */
function MissionEngine({ style }: { readonly style: DashboardStyleDefinition }) {
  const { setZoom } = usePageData();
  const lead = <MissionTitle />;
  return (
    <Suspense
      fallback={
        <>
          <div className="mission-head">{lead}</div>
          <LoadingIndicator />
        </>
      }
    >
      <DashboardEngine
        style={style}
        registry={WIDGET_REGISTRY}
        lead={lead}
        controls={(settings) => <MissionControls settings={settings} />}
        note={(settings) => <MissionNote settings={settings} />}
        onRange={() => {
          setZoom(null);
        }}
      />
    </Suspense>
  );
}

/**
 * The Dashboard: the recovery notice of the station (while one is open) above the widget engine, which draws the
 * layout of the person for the chosen style (ADR-044). Every widget shows real data or a standard state;
 * nothing is simulated.
 */
export function DashboardPage({
  services = APPLICATION_SERVICES,
  monitorServices = APPLICATION_MONITOR,
  sdrServices = APPLICATION_SDR,
  processingServices = { pipelines: { api, socket }, monitor: monitorServices },
  recoveryServices = APPLICATION_RECOVERY,
  contentServices = APPLICATION_CONTENT,
  historyApi = api,
  styleOverride,
}: {
  readonly services?: DashboardServices;
  readonly monitorServices?: MonitorServices;
  readonly sdrServices?: SdrBlockServices;
  readonly processingServices?: ProcessingServices;
  /** The recovery reports (task 158); the application's by default. */
  readonly recoveryServices?: RecoveryApi | undefined;
  /** The products, alerts, receptions and receivers the image strip, the event log and the spectrum read. */
  readonly contentServices?: ContentServices;
  /** The metrics history resources of the charts, cards and tables. */
  readonly historyApi?: PageDataServices['api'];
  /** A style drawn in place of the person's choice: a seam for the tests of one widget on a page of its own. */
  readonly styleOverride?: DashboardStyleDefinition;
}) {
  const { t } = useI18n();
  const styleId = useEffectiveDashboardStyle();
  const style = styleOverride ?? DASHBOARD_STYLES_DATA[drawnStyle(styleId)] ?? DASHBOARD_STYLES_DATA['widgets-story'];
  const widgetServices = useMemo<WidgetServices>(
    () => ({ overview: services, monitor: monitorServices, sdr: sdrServices, processing: processingServices, content: contentServices }),
    [services, monitorServices, sdrServices, processingServices, contentServices],
  );
  const dataServices = useMemo<PageDataServices>(() => ({ api: historyApi, monitor: monitorServices }), [historyApi, monitorServices]);

  const story = style?.chrome?.story === true;
  const analytics = style?.chrome?.analytics === true;
  const mission = style?.chrome?.mission === true;
  const chain = style?.chrome?.chain === true;
  const loadName = useCallback((signal: AbortSignal) => (story ? services.api.getSystemInfo({ signal }) : Promise.resolve(null)), [services, story]);
  const info = useRequest(loadName);

  return (
    <>
      {/* The choice of style stands above everything, in the same place in every style (order of the owner). */}
      {style !== undefined && (
        <div className="dashboard-top">
          <StyleChooser drawn={style.id} />
        </div>
      )}
      {analytics ? <h1 className="visually-hidden">{t('modules.dashboard')}</h1> : !story && !mission && !chain && <PageHeader title={t('modules.dashboard')} />}
      <div className={story ? 'dashboard dashboard-story' : analytics ? 'dashboard dashboard-analytics' : mission ? 'dashboard dashboard-mission' : chain ? 'dashboard dashboard-chain' : 'dashboard'}>
        <RecoveryNotice services={recoveryServices} />
        {style !== undefined && (
          <WidgetServicesContext.Provider value={widgetServices}>
            <PageDataProvider services={dataServices}>
              {story ? (
                <StoryEngine key={style.id} style={style} name={info.data?.name ?? null} />
              ) : analytics ? (
                <AnalyticsEngine key={style.id} style={style} />
              ) : mission ? (
                <MissionEngine key={style.id} style={style} />
              ) : chain ? (
                <ChainEngine key={style.id} style={style} />
              ) : (
                <Suspense fallback={<LoadingIndicator />}>
                  <DashboardEngine key={style.id} style={style} registry={WIDGET_REGISTRY} />
                </Suspense>
              )}
            </PageDataProvider>
          </WidgetServicesContext.Provider>
        )}
      </div>
    </>
  );
}
