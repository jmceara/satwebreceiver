// SPDX-License-Identifier: GPL-3.0-or-later

import { lazy, Suspense, useMemo, type ReactNode } from 'react';

import { api, socket } from '../../api';
import type { Measurement, MonitorSnapshot } from '../../api/types';
import { Badge, type Tone } from '../../components/Badge';
import { formatBytes } from '../../components/bytes';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { MeasurementValue } from '../../components/MeasurementValue';
import { StatGrid, StatTile } from '../../components/StatTile';
import { StateBadge } from '../../components/StateBadge';
import type { ChartSeries } from '../../components/TimeSeriesChart';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { useMonitor, type MonitorServices } from '../dashboard/useMonitor';
import { chartData, coreNames, LINE_COLORS, type LineDef, volumesOf } from './charts';
import { useMonitorHistory, type HistoryServices, type HistoryState } from './useMonitorHistory';

// The plotting library is loaded when the first chart is drawn, not with the rest of the interface.
const TimeSeriesChart = lazy(() =>
  import('../../components/TimeSeriesChart').then((module) => ({ default: module.TimeSeriesChart })),
);

export interface SystemMonitorServices {
  readonly monitor: MonitorServices;
  readonly history: HistoryServices;
}

const APPLICATION_SERVICES: SystemMonitorServices = { monitor: { api, socket }, history: { api } };
const SECONDS_PER_DAY = 86_400;
const LEVEL_TONES: Readonly<Record<string, Tone>> = { normal: 'success', elevated: 'info', high: 'attention', critical: 'error' };
/** Constant: the chart builds its plot again when the range changes identity. */
const PERCENT_RANGE: readonly [number, number] = [0, 100];
const LEVELS = ['normal', 'elevated', 'high', 'critical'];

function numeric(measurement: Measurement | undefined): number | null {
  return measurement !== undefined && measurement.provenance !== 'unavailable' && typeof measurement.value === 'number'
    ? measurement.value
    : null;
}

interface ChartCardProps {
  readonly title: string;
  readonly lines: readonly LineDef[];
  readonly unit: string;
  readonly history: HistoryState;
  readonly yRange?: readonly [number | null, number | null];
}

/** One history chart: the lines of the card, or the reason there is nothing to draw. */
function ChartCard({ title, lines, unit, history, yRange }: ChartCardProps) {
  const { t } = useI18n();
  const series = history.status === 'ready' ? history.series : null;
  const { data, drawn } = useMemo(
    () => (series === null ? { data: [], drawn: [] as readonly LineDef[] } : chartData(lines, series)),
    [lines, series],
  );
  const chartSeries = useMemo<readonly ChartSeries[]>(
    () =>
      drawn.map((line, index) => ({
        name: line.name,
        label: line.label,
        unit,
        color: LINE_COLORS[index % LINE_COLORS.length] ?? '--acc-info',
        kind: 'line',
      })),
    [drawn, unit],
  );
  return (
    <div className="monitor-chart">
      <h3>{title}</h3>
      {history.status === 'loading' && <LoadingIndicator />}
      {history.status === 'error' && <ErrorBlock error={history.error} onRetry={history.reload} />}
      {history.status === 'ready' && data.length === 0 && <p className="monitor-note">{t('systemMonitor.noHistory')}</p>}
      {history.status === 'ready' && data.length > 0 && (
        <Suspense fallback={<LoadingIndicator />}>
          <TimeSeriesChart series={chartSeries} data={data} label={title} yRange={yRange} />
        </Suspense>
      )}
    </div>
  );
}

function uptimeText(seconds: number, t: ReturnType<typeof useI18n>['t']): string {
  const whole = Math.floor(seconds);
  const days = Math.floor(whole / SECONDS_PER_DAY);
  const rest = whole % SECONDS_PER_DAY;
  const clock = [Math.floor(rest / 3600), Math.floor((rest % 3600) / 60), rest % 60]
    .map((part) => String(part).padStart(2, '0'))
    .join(':');
  return days > 0 ? t('dashboard.uptimeWithDays', { days, time: clock }) : clock;
}

function SystemSection({ snapshot, stale }: { readonly snapshot: MonitorSnapshot; readonly stale: boolean }) {
  const { t } = useI18n();
  const find = (name: string) => snapshot.measurements.find((m) => m.name === name);
  const uptime = find('general.uptime');
  const uptimeSeconds = numeric(uptime);
  const text: readonly (readonly [string, string])[] = [
    ['general.os', t('dashboard.os')],
    ['general.hardware_model', t('dashboard.hardwareModel')],
    ['general.architecture', t('systemMonitor.architecture')],
    ['general.version', t('dashboard.version')],
  ];
  return (
    <StatGrid>
      <StatTile label={t('dashboard.state')} tone="info" compact>
        {find('general.state') === undefined ? '—' : <MeasurementValue measurement={find('general.state') as Measurement} stale={stale} />}
      </StatTile>
      <StatTile label={t('dashboard.uptime')} tone="info">
        <MeasurementValue
          measurement={{ unit: 's', value: uptimeSeconds, provenance: uptimeSeconds === null ? 'unavailable' : (uptime?.provenance ?? 'measured') }}
          stale={stale}
          format={(value) => uptimeText(value, t)}
        />
      </StatTile>
      {text.map(([name, label]) => {
        const found = find(name);
        return (
          <StatTile key={name} label={label} tone="identity" compact>
            {found === undefined ? '—' : <MeasurementValue measurement={found} stale={stale} />}
          </StatTile>
        );
      })}
    </StatGrid>
  );
}

function Section({ title, children }: { readonly title: string; readonly children: ReactNode }) {
  return (
    <Card>
      <CardHeader title={title} level={2} />
      <CardBody>{children}</CardBody>
    </Card>
  );
}

/** The counters of the request rate limiter (task 121), in display order, with their label keys. */
const RATE_LIMIT_LABELS = {
  'api.rate_limited.read': 'read',
  'api.rate_limited.write': 'write',
  'api.rate_limited.heavy': 'heavy',
  'api.rate_limited.auth': 'auth',
  'api.rate_limited.websocket': 'websocket',
  'api.rate_limited.static': 'static',
  'api.sign_in_throttled': 'signInThrottled',
  'api.rate_limit_evictions': 'evictions',
} as const;
const RATE_LIMIT_MEASUREMENTS = Object.keys(RATE_LIMIT_LABELS) as (keyof typeof RATE_LIMIT_LABELS)[];

/** The current value of a measurement with the label above it, as a tile with the thresholds' tone. */
function Tile({ label, measurement, stale, format }: { readonly label: string; readonly measurement: Measurement | undefined; readonly stale: boolean; readonly format?: (value: number) => string }) {
  const value = numeric(measurement);
  const limits = measurement?.thresholds ?? null;
  const tone: Tone = limits === null || value === null ? 'info' : value >= limits.error ? 'error' : value >= limits.warning ? 'attention' : 'info';
  return (
    <StatTile label={label} tone={tone}>
      {measurement === undefined ? '—' : <MeasurementValue measurement={measurement} stale={stale} format={format} />}
    </StatTile>
  );
}

/**
 * System Monitor (task 157): every measurement of the monitoring with its recent history. The current
 * values come from the monitor channel, the history from `GET /api/v1/monitor/history/{name}` and then
 * from the same channel; a value no source provides is "—", an estimate is marked, nothing is simulated.
 */
export function SystemMonitorPage({ services = APPLICATION_SERVICES }: { readonly services?: SystemMonitorServices }) {
  const { t, formatNumber } = useI18n();
  const monitor = useMonitor(services.monitor);
  const snapshot = monitor.status === 'ready' ? monitor.snapshot : null;
  const measurements = snapshot?.measurements;
  const cores = useMemo(() => (measurements === undefined ? [] : coreNames(measurements)), [measurements]);
  const volumes = useMemo(() => (measurements === undefined ? [] : volumesOf(measurements)), [measurements]);

  const cpuLines = useMemo<readonly LineDef[]>(
    () => [
      { name: 'cpu.usage_percent', label: t('systemMonitor.cpuTotal') },
      { name: 'cpu.process_percent', label: t('dashboard.cpuApplication') },
    ],
    [t],
  );
  const coreLines = useMemo<readonly LineDef[]>(
    () => cores.map((name, index) => ({ name, label: t('systemMonitor.core', { index }) })),
    [cores, t],
  );
  const memoryLines = useMemo<readonly LineDef[]>(() => [{ name: 'memory.used_percent', label: t('dashboard.memory') }], [t]);
  const temperatureLines = useMemo<readonly LineDef[]>(
    () => [{ name: 'temperature.cpu_celsius', label: t('dashboard.temperature') }],
    [t],
  );
  const volumeLines = useMemo<readonly LineDef[]>(
    () => volumes.map((volume) => ({ name: volume.name, label: volume.mount ?? volume.name })),
    [volumes],
  );
  const namesKey = [cpuLines, coreLines, memoryLines, temperatureLines, volumeLines]
    .flatMap((lines) => lines.map((line) => line.name))
    .join(',');
  // The names are the same for every sample; the key keeps the list stable between them.
  const names = useMemo(() => (namesKey === '' ? [] : namesKey.split(',')), [namesKey]);
  const history = useMonitorHistory(services.history, snapshot, snapshot === null ? [] : names);

  const header = <PageHeader title={t('modules.systemMonitor')} subtitle={t('systemMonitor.intro')} />;
  if (monitor.status === 'loading') {
    return (
      <>
        {header}
        <LoadingIndicator />
      </>
    );
  }
  if (monitor.status === 'error') {
    return (
      <>
        {header}
        <ErrorBlock error={monitor.error} onRetry={monitor.reload} />
      </>
    );
  }

  const { stale, measurement } = monitor;
  const all = monitor.snapshot.measurements;
  const bytes = (value: number) => formatBytes(value, formatNumber);
  const processing = all.filter((m) => /^(threads|reception|pipeline)\./.test(m.name));
  const limited = RATE_LIMIT_MEASUREMENTS.map((name) => ({ name, measurement: measurement(name) })).filter(
    (entry) => entry.measurement !== undefined,
  );
  const level = monitor.snapshot.degradationLevel;
  const paused = history.status === 'ready' && history.paused;
  const categories = all.filter((m) => /^storage\.[a-z]+_bytes$/.test(m.name));

  return (
    <>
      {header}
      {paused && <p className="monitor-note">{t('systemMonitor.paused')}</p>}
      <div className="monitor-sections">
        <Section title={t('systemMonitor.system')}>
          <SystemSection snapshot={monitor.snapshot} stale={stale} />
        </Section>
        <Section title={t('dashboard.cpu')}>
          <StatGrid>
            <Tile label={t('systemMonitor.cpuTotal')} measurement={measurement('cpu.usage_percent')} stale={stale} />
            <Tile label={t('dashboard.cpuApplication')} measurement={measurement('cpu.process_percent')} stale={stale} />
          </StatGrid>
          <ChartCard title={t('systemMonitor.cpuHistory')} lines={cpuLines} unit="%" history={history} yRange={PERCENT_RANGE} />
          {coreLines.length > 0 && (
            <ChartCard title={t('systemMonitor.coresHistory')} lines={coreLines} unit="%" history={history} yRange={PERCENT_RANGE} />
          )}
        </Section>
        <Section title={t('dashboard.memory')}>
          <StatGrid>
            <Tile label={t('systemMonitor.memoryUsed')} measurement={measurement('memory.used_percent')} stale={stale} />
            <Tile label={t('systemMonitor.memoryBytes')} measurement={measurement('memory.used_bytes')} stale={stale} format={bytes} />
            <Tile label={t('systemMonitor.memoryTotal')} measurement={measurement('memory.total_bytes')} stale={stale} format={bytes} />
            <Tile label={t('systemMonitor.memoryApplication')} measurement={measurement('memory.process_bytes')} stale={stale} format={bytes} />
          </StatGrid>
          <ChartCard title={t('systemMonitor.memoryHistory')} lines={memoryLines} unit="%" history={history} yRange={PERCENT_RANGE} />
        </Section>
        <Section title={t('dashboard.temperature')}>
          <StatGrid>
            <Tile label={t('dashboard.temperature')} measurement={measurement('temperature.cpu_celsius')} stale={stale} />
            <Tile label={t('dashboard.throttling')} measurement={measurement('temperature.throttled')} stale={stale} />
          </StatGrid>
          <ChartCard title={t('systemMonitor.temperatureHistory')} lines={temperatureLines} unit="°C" history={history} />
        </Section>
        <Section title={t('dashboard.storage')}>
          <StatGrid>
            {volumes.map((volume) => (
              <Tile
                key={volume.name}
                label={t('dashboard.storageVolumeNamed', { mount: volume.mount ?? volume.name })}
                measurement={measurement(volume.name)}
                stale={stale}
              />
            ))}
            {categories.map((category) => (
              <Tile key={category.name} label={category.name.slice('storage.'.length, -'_bytes'.length)} measurement={category} stale={stale} format={bytes} />
            ))}
          </StatGrid>
          {volumes.length === 0 && categories.length === 0 && <p className="monitor-note">{t('systemMonitor.noStorage')}</p>}
          {volumeLines.length > 0 && (
            <ChartCard title={t('systemMonitor.storageHistory')} lines={volumeLines} unit="%" history={history} yRange={PERCENT_RANGE} />
          )}
        </Section>
        <Section title={t('systemMonitor.degradation')}>
          <p>
            <Badge tone={LEVEL_TONES[level] ?? 'info'}>
              {LEVELS.includes(level) ? t(`systemMonitor.levels.${level as 'normal'}`) : level}
            </Badge>
          </p>
          <p className="monitor-note">{t('systemMonitor.degradationHelp')}</p>
        </Section>
        {limited.length > 0 && (
          <Section title={t('systemMonitor.rateLimit.title')}>
            <StatGrid>
              {limited.map(({ name, measurement: m }) => (
                <Tile key={name} label={t(`systemMonitor.rateLimit.${RATE_LIMIT_LABELS[name]}`)} measurement={m} stale={stale} />
              ))}
            </StatGrid>
            <p className="monitor-note">{t('systemMonitor.rateLimit.help')}</p>
          </Section>
        )}
        <Section title={t('systemMonitor.processing')}>
          {processing.length === 0 ? (
            <div className="monitor-unavailable">
              <StateBadge state="Not Implemented" />
              <p className="monitor-note">{t('systemMonitor.processingNone')}</p>
            </div>
          ) : (
            <StatGrid>
              {processing.map((m) => (
                <Tile key={m.name} label={m.name.replace(/^(threads|reception|pipeline)\./, '').replaceAll('_', ' ')} measurement={m} stale={stale} />
              ))}
            </StatGrid>
          )}
        </Section>
      </div>
    </>
  );
}
