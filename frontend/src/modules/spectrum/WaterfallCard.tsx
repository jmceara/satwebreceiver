// SPDX-License-Identifier: GPL-3.0-or-later

import { Trash2 } from 'lucide-react';
import { useCallback, useEffect, useMemo, useState, type ReactNode } from 'react';

import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Select } from '../../components/Select';
import { frequencyWindow, type FrequencyWindow } from '../../components/spectrumPlot';
import { WaterfallCanvas } from '../../components/WaterfallCanvas';
import {
  COLOR_MAPS,
  DEFAULT_COLOR_MAP,
  DEFAULT_LEVEL_RANGE,
  HISTORY_CHOICES,
  LEVEL_LIMITS,
  MIN_LEVEL_SPAN_DB,
  NO_ZOOM,
  ROW_RATE_CHOICES,
  TIME_CHOICES,
  ZOOM_CHOICES,
  clampRange,
  type ColorMapName,
  type FrequencyZoom,
  type LevelRange,
  zoomWindow,
  type WaterfallHistory,
} from '../../components/waterfallPlot';
import { useI18n } from '../../i18n/useI18n';

const MAP_KEYS = {
  classic: 'spectrum.waterfall.maps.classic',
  viridis: 'spectrum.waterfall.maps.viridis',
  heat: 'spectrum.waterfall.maps.heat',
  grayscale: 'spectrum.waterfall.maps.grayscale',
} as const satisfies Record<ColorMapName, string>;

/** Levels offered for the two ends of the color range, every 10 dB. */
const MIN_CHOICES = rangeSteps(LEVEL_LIMITS.min, LEVEL_LIMITS.max - MIN_LEVEL_SPAN_DB);
const MAX_CHOICES = rangeSteps(LEVEL_LIMITS.min + MIN_LEVEL_SPAN_DB, LEVEL_LIMITS.max);

function rangeSteps(from: number, to: number): number[] {
  const values: number[] = [];
  for (let value = from; value <= to; value += 10) values.push(value);
  return values;
}

interface WaterfallCardProps {
  /** The rows received; the stream of the analyzer feeds it. */
  readonly history: WaterfallHistory;
  /** The spectrum rate in force (frames per second), the most rows per second the waterfall can take. */
  readonly spectrumRate: number | null;
  readonly paused: boolean;
  readonly fallbackWindow: FrequencyWindow | null;
  readonly deviceName: string;
  /** Layer drawn over the plot (the markers); receives a reader of the frequency window the plot shows. */
  readonly overlay?: (getWindow: () => FrequencyWindow | null) => ReactNode;
}

/** The waterfall of the receiver: the history of the spectrum frames the analyzer already receives. */
export function WaterfallCard({ history, spectrumRate, paused, fallbackWindow, deviceName, overlay }: WaterfallCardProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;

  const [colorMap, setColorMap] = useState<ColorMapName>(DEFAULT_COLOR_MAP);
  const [range, setRange] = useState<LevelRange>(DEFAULT_LEVEL_RANGE);
  const [zoom, setZoom] = useState<FrequencyZoom>(NO_ZOOM);
  const [timeRows, setTimeRows] = useState<number>(TIME_CHOICES[0]);
  const [rowRate, setRowRate] = useState<number>(history.rowsPerSecond);
  const [limit, setLimit] = useState<number>(history.capacity);

  const viewWindow = useCallback((): FrequencyWindow | null => {
    const newest = history.at(0);
    const full = newest === undefined ? fallbackWindow : frequencyWindow(newest.centerHz, newest.spanHz);
    return full === null ? null : zoomWindow(full, zoom);
  }, [history, fallbackWindow, zoom]);

  const rates = useMemo<number[]>(
    () => ROW_RATE_CHOICES.filter((rate) => spectrumRate === null || rate <= spectrumRate),
    [spectrumRate],
  );
  const effectiveRate = Math.min(rowRate, spectrumRate ?? rowRate);
  useEffect(() => {
    history.setRowsPerSecond(effectiveRate);
  }, [history, effectiveRate]);
  useEffect(() => {
    history.resize(limit);
  }, [history, limit]);

  // The row count changes at the pace of the rows; the readout follows twice a second.
  const [rows, setRows] = useState(history.length);
  useEffect(() => {
    const timer = setInterval(() => {
      setRows(history.length);
    }, 500);
    return () => {
      clearInterval(timer);
    };
  }, [history]);

  const format = useMemo(
    () => (value: number, digits: number) =>
      formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits }),
    [formatNumber],
  );
  const formatClock = useMemo(() => {
    const clock = new Intl.DateTimeFormat(i18n.language, {
      hour: '2-digit',
      minute: '2-digit',
      second: '2-digit',
      hourCycle: 'h23',
    });
    return (micros: number) => clock.format(new Date(micros / 1000));
  }, [i18n.language]);

  const levelOption = (level: number) => (
    <option key={level} value={level}>
      {t('spectrum.units.dbfs', { value: formatNumber(level) })}
    </option>
  );

  return (
    <Card>
      <CardHeader
        title={t('spectrum.waterfall.title')}
        actions={
          <Button
            onClick={() => {
              history.clear();
              setRows(0);
            }}
          >
            <Icon icon={Trash2} />
            {t('spectrum.waterfall.clear')}
          </Button>
        }
      />
      <CardBody>
        <p className="spectrum-note">
          {paused ? t('spectrum.waterfall.paused') : t('spectrum.waterfall.live')}
        </p>
        <div className="spectrum-plot-wrap">
          <WaterfallCanvas
            history={history}
            colorMap={colorMap}
            range={range}
            zoom={zoom}
            timeRows={timeRows}
            fallbackWindow={fallbackWindow}
            label={t('spectrum.waterfall.label', { device: deviceName })}
            frequencyUnit={t('spectrum.axis.frequencyUnit')}
            formatNumber={format}
            formatClock={formatClock}
          />
          {overlay?.(viewWindow)}
        </div>
        <dl className="waterfall-readout">
          <div>
            <dt>{t('spectrum.waterfall.rows')}</dt>
            <dd>{t('spectrum.waterfall.rowsOf', { rows: formatNumber(rows), limit: formatNumber(history.capacity) })}</dd>
          </div>
        </dl>
        <div className="waterfall-controls">
          <div className="form-grid">
            <Field label={t('spectrum.waterfall.colorMap')}>
              {(control) => (
                <Select
                  {...control}
                  value={colorMap}
                  onChange={(event) => {
                    setColorMap(event.target.value as ColorMapName);
                  }}
                >
                  {COLOR_MAPS.map((name) => (
                    <option key={name} value={name}>
                      {t(MAP_KEYS[name])}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('spectrum.waterfall.minLevel')} help={t('spectrum.waterfall.levelHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={range.minDb}
                  onChange={(event) => {
                    setRange(clampRange({ ...range, minDb: Number(event.target.value) }, 'min'));
                  }}
                >
                  {MIN_CHOICES.map(levelOption)}
                </Select>
              )}
            </Field>
            <Field label={t('spectrum.waterfall.maxLevel')}>
              {(control) => (
                <Select
                  {...control}
                  value={range.maxDb}
                  onChange={(event) => {
                    setRange(clampRange({ ...range, maxDb: Number(event.target.value) }, 'max'));
                  }}
                >
                  {MAX_CHOICES.map(levelOption)}
                </Select>
              )}
            </Field>
            <Field label={t('spectrum.waterfall.zoom')} help={t('spectrum.waterfall.zoomHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={zoom.factor}
                  onChange={(event) => {
                    setZoom({ ...zoom, factor: Number(event.target.value) });
                  }}
                >
                  {ZOOM_CHOICES.map((factor) => (
                    <option key={factor} value={factor}>
                      {t('spectrum.waterfall.zoomFactor', { factor: formatNumber(factor) })}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('spectrum.waterfall.position')}>
              {(control) => (
                <input
                  {...control}
                  className="waterfall-pan"
                  type="range"
                  min={0}
                  max={1}
                  step={0.01}
                  value={zoom.position}
                  disabled={zoom.factor <= 1}
                  onChange={(event) => {
                    setZoom({ ...zoom, position: Number(event.target.value) });
                  }}
                />
              )}
            </Field>
            <Field label={t('spectrum.waterfall.timeZoom')}>
              {(control) => (
                <Select
                  {...control}
                  value={timeRows}
                  onChange={(event) => {
                    setTimeRows(Number(event.target.value));
                  }}
                >
                  {TIME_CHOICES.map((choice) => (
                    <option key={choice} value={choice}>
                      {choice === 0
                        ? t('spectrum.waterfall.timeAll')
                        : t('spectrum.waterfall.timeRows', { rows: formatNumber(choice) })}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
            <Field label={t('spectrum.waterfall.rowRate')} help={t('spectrum.waterfall.rowRateHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={effectiveRate}
                  onChange={(event) => {
                    setRowRate(Number(event.target.value));
                  }}
                >
                  {(rates.includes(effectiveRate) ? rates : [...rates, effectiveRate].sort((a, b) => a - b)).map(
                    (rate) => (
                      <option key={rate} value={rate}>
                        {t('spectrum.units.fps', { value: formatNumber(rate) })}
                      </option>
                    ),
                  )}
                </Select>
              )}
            </Field>
            <Field label={t('spectrum.waterfall.history')} help={t('spectrum.waterfall.historyHelp')}>
              {(control) => (
                <Select
                  {...control}
                  value={limit}
                  onChange={(event) => {
                    setLimit(Number(event.target.value));
                  }}
                >
                  {HISTORY_CHOICES.map((choice) => (
                    <option key={choice} value={choice}>
                      {t('spectrum.waterfall.timeRows', { rows: formatNumber(choice) })}
                    </option>
                  ))}
                </Select>
              )}
            </Field>
          </div>
        </div>
      </CardBody>
    </Card>
  );
}
