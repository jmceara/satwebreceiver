// SPDX-License-Identifier: GPL-3.0-or-later

import { lazy, Suspense, useCallback, useEffect, useMemo, useState } from 'react';
import { useSearchParams } from 'react-router';

import { api, socket } from '../../api';
import { useConnection } from '../../api/connection';
import type { Provenance, QualityMeasurement } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { MeasurementValue } from '../../components/MeasurementValue';
import { StateBadge } from '../../components/StateBadge';
import { TabPanel } from '../../components/TabPanel';
import { Tabs, type TabItem } from '../../components/Tabs';
import type { ChartSeries } from '../../components/TimeSeriesChart';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { CHARTS, type ChartDef, chartData, currentOf, namesOf } from './charts';
import { changeTime, markersOf, useSettingChanges, valueText, type SettingChangesState } from './settingChanges';
import { type QualityServices, rangeOf, RANGES, type SeriesState, useQualitySeries } from './useQualitySeries';

// The plotting library is loaded when the first chart is drawn, not with the rest of the interface.
const TimeSeriesChart = lazy(() =>
  import('../../components/TimeSeriesChart').then((module) => ({ default: module.TimeSeriesChart })),
);

const APPLICATION_SERVICES: QualityServices = { api, socket };
const ID_PREFIX = 'quality-range';
const FALLBACK_WIDTH = 720;

interface ChartCardProps {
  readonly def: ChartDef;
  readonly state: SeriesState;
  readonly measurements: readonly QualityMeasurement[];
  readonly stale: boolean;
  /** Receiver setting changes in the range, seconds (task 262). */
  readonly markers: readonly number[];
}

/** Provenance of the value shown: the one of the monitor, `calculated` for a rate computed here. */
function provenanceOf(def: ChartDef, measurement: QualityMeasurement | undefined): Provenance {
  if (def.series[0]?.transform === 'rate') return 'calculated';
  return measurement?.provenance ?? 'calculated';
}

function ChartCard({ def, state, measurements, stale, markers }: ChartCardProps) {
  const { t, language } = useI18n();
  const series = useMemo<readonly ChartSeries[]>(
    () =>
      def.series.map((entry) => ({
        name: entry.name,
        label: t(entry.labelKey),
        unit: def.unit,
        color: entry.color,
        kind: entry.kind,
      })),
    // The labels depend on the language only.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [def, language],
  );
  const data = useMemo(() => (state.status === 'ready' ? chartData(def, state.values) : []), [def, state]);
  const title = t(def.titleKey);
  const unavailable = def.names.length === 0;
  const first = def.names[0];
  const measurement = measurements.find((item) => item.name === first);
  const current = currentOf(data);
  return (
    <Card className="quality-card">
      <CardHeader title={title} subtitle={t(def.helpKey)} level={2} />
      <CardBody>
        {unavailable ? (
          <div className="quality-unavailable">
            <StateBadge state="Not Implemented" />
            <p>{def.noteKey === undefined ? t('receptionQuality.unavailable') : t(def.noteKey)}</p>
          </div>
        ) : (
          <>
            <p className="quality-current">
              <span className="quality-current-label">{t('receptionQuality.current')}</span>{' '}
              <MeasurementValue
                measurement={{ unit: def.unit, value: current, provenance: current === null ? 'unavailable' : provenanceOf(def, measurement) }}
                stale={stale}
              />
            </p>
            {state.status === 'loading' && <LoadingIndicator />}
            {state.status === 'error' && <ErrorBlock error={state.error} onRetry={state.reload} />}
            {state.status === 'ready' && data.length === 0 && (
              <p className="quality-empty">{t('receptionQuality.noData')}</p>
            )}
            {state.status === 'ready' && data.length > 0 && (
              <Suspense fallback={<LoadingIndicator />}>
                <TimeSeriesChart series={series} data={data} label={title} yRange={def.yRange} markers={markers} />
              </Suspense>
            )}
            {def.noteKey !== undefined && <p className="quality-note">{t(def.noteKey)}</p>}
          </>
        )}
      </CardBody>
    </Card>
  );
}

/** The receiver setting changes of the range, in text: the dashed lines of the charts (task 262). */
function SettingChangesCard({ changes }: { readonly changes: SettingChangesState }) {
  const { t, formatNumber } = useI18n();
  const words = {
    on: t('receptionQuality.settings.on'),
    off: t('receptionQuality.settings.off'),
    db: (value: number) => t('sdr.units.db', { value: formatNumber(value) }),
  };
  const shown = (setting: Parameters<typeof valueText>[0], value: unknown) =>
    valueText(setting, value, words) ?? t('receptionQuality.settings.unreadable');
  return (
    <Card className="quality-card" data-testid="quality-setting-changes">
      <CardHeader title={t('receptionQuality.settings.title')} subtitle={t('receptionQuality.settings.help')} level={2} />
      <CardBody>
        {changes.status === 'loading' && <LoadingIndicator />}
        {changes.status === 'error' && <ErrorBlock error={changes.error} onRetry={changes.reload} />}
        {changes.status === 'ready' && changes.items.length === 0 && (
          <p className="quality-empty">{t('receptionQuality.settings.none')}</p>
        )}
        {changes.status === 'ready' && changes.items.length > 0 && (
          <ul className="quality-changes">
            {changes.items.map((item) => (
              <li key={`${item.reception}-${String(item.seq)}`}>
                <span className="quality-change-time">{changeTime(item.changedAt)}</span>{' '}
                <strong>{t(`receptionQuality.settings.setting.${item.setting}`)}</strong>{' '}
                {item.previous === null
                  ? t('receptionQuality.settings.atStart', { value: shown(item.setting, item.value) })
                  : t('receptionQuality.settings.changed', {
                      previous: shown(item.setting, item.previous),
                      value: shown(item.setting, item.value),
                    })}{' '}
                <span className="quality-note">
                  {t('receptionQuality.settings.reception', { id: item.reception })}
                  {item.actor === null ? ` - ${t('receptionQuality.settings.noActor')}` : ` - ${item.actor}`}
                </span>
              </li>
            ))}
          </ul>
        )}
        {changes.truncated && <p className="quality-note">{t('receptionQuality.settings.truncated')}</p>}
      </CardBody>
    </Card>
  );
}

/** The width of an element, followed with a `ResizeObserver`; `FALLBACK_WIDTH` until it has one. */
function useWidth(): readonly [(element: HTMLDivElement | null) => void, number] {
  const [element, setElement] = useState<HTMLDivElement | null>(null);
  const [width, setWidth] = useState(0);
  useEffect(() => {
    if (element === null || typeof ResizeObserver === 'undefined') return undefined;
    const observer = new ResizeObserver(() => {
      setWidth(element.clientWidth);
    });
    observer.observe(element);
    return () => {
      observer.disconnect();
    };
  }, [element]);
  return [setElement, width > 0 ? width : FALLBACK_WIDTH];
}

/** Reception Quality: time-series charts of the reception from the quality history (task 227). */
export function ReceptionQualityPage({ services = APPLICATION_SERVICES }: { readonly services?: QualityServices }) {
  const { t } = useI18n();
  const { stale } = useConnection();
  const [params, setParams] = useSearchParams();
  const range = rangeOf(params.get('range'));
  const loadMeasurements = useCallback((signal: AbortSignal) => services.api.getQualityMeasurements({ signal }), [services.api]);
  const measurements = useRequest(loadMeasurements);
  const [gridRef, width] = useWidth();
  const names = useMemo(() => namesOf(CHARTS), []);
  const state = useQualitySeries(services, range, names, width);
  const changes = useSettingChanges(services.api, range);
  const markers = useMemo(() => markersOf(changes.items), [changes.items]);

  const keepDays = measurements.data?.keepDays;
  const items = useMemo<readonly TabItem[]>(
    () =>
      RANGES.filter((item) => item.days === 0 || keepDays === undefined || item.days <= keepDays).map((item) => ({
        id: item.id,
        label: t(`receptionQuality.ranges.${item.id}`),
      })),
    [keepDays, t],
  );

  const header = <PageHeader title={t('modules.receptionQuality')} subtitle={t('receptionQuality.intro')} />;
  if (measurements.status === 'error' && measurements.data === null) {
    return (
      <>
        {header}
        <ErrorBlock error={measurements.error} onRetry={measurements.reload} />
      </>
    );
  }
  if (measurements.data === null) {
    return (
      <>
        {header}
        <LoadingIndicator />
      </>
    );
  }
  const selected = range.id;
  return (
    <>
      {header}
      {!measurements.data.enabled && (
        <Alert tone="attention" title={t('receptionQuality.disabledTitle')}>
          {t('receptionQuality.disabled')}
        </Alert>
      )}
      <Tabs
        label={t('receptionQuality.rangeLabel')}
        idPrefix={ID_PREFIX}
        items={items}
        selected={selected}
        onSelect={(id) => {
          setParams(
            (previous) => {
              const next = new URLSearchParams(previous);
              next.set('range', id);
              return next;
            },
            { replace: true },
          );
        }}
      />
      {items.map((item) => (
        <TabPanel key={item.id} idPrefix={ID_PREFIX} id={item.id} selected={item.id === selected}>
          {item.id === selected && (
            <>
              {selected !== 'live' && state.status === 'ready' && (
                <p className="quality-bucket">
                  {t('receptionQuality.bucket', { count: state.bucketMinutes })}
                </p>
              )}
              {selected === 'live' && <p className="quality-bucket">{t('receptionQuality.liveNote')}</p>}
              <div className="quality-grid" ref={gridRef}>
                {CHARTS.map((def) => (
                  <ChartCard
                    key={def.id}
                    def={def}
                    state={state}
                    measurements={measurements.data?.measurements ?? []}
                    stale={selected === 'live' && stale}
                    markers={markers}
                  />
                ))}
              </div>
              <SettingChangesCard changes={changes} />
            </>
          )}
        </TabPanel>
      ))}
    </>
  );
}
