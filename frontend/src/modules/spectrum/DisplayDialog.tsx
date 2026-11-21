// SPDX-License-Identifier: GPL-3.0-or-later

import { Trash2 } from 'lucide-react';
import { useEffect, useMemo, useState, type ReactNode } from 'react';

import type { SpectrumConfig, SpectrumInfo } from '../../api/types';
import { presentApiError } from '../../api/present';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { Icon } from '../../components/Icon';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { TabPanel } from '../../components/TabPanel';
import { Tabs } from '../../components/Tabs';
import { PALETTES, type CustomColors, type PaletteName } from '../../components/spectrumPalette';
import { RANGE_LIMITS, REFERENCE_LIMITS } from '../../components/spectrumPlot';
import { presetOf, SMOOTHING_LIMITS, SMOOTHING_PRESETS, type SmoothingPreset } from '../../components/spectrumSmoothing';
import {
  clampRange,
  COLOR_MAPS,
  colorTable,
  cssColorOf,
  LEVEL_LIMITS,
  LINE_HEIGHT_CHOICES,
  MIN_LEVEL_SPAN_DB,
  ROW_RATE_CHOICES,
  type ColorMapName,
  type WaterfallHistory,
} from '../../components/waterfallPlot';
import { useI18n } from '../../i18n/useI18n';
import { AverageCard } from './AverageCard';
import type { DisplaySettings } from './displaySettings';
import { PeakHoldCard } from './PeakHoldCard';
import type { PeakHold } from './peakHold';
import type { SpectrumServices } from './services';
import type { Command } from './useCommand';

const MAP_KEYS = {
  receiver: 'spectrum.waterfall.maps.receiver',
  classic: 'spectrum.waterfall.maps.classic',
  viridis: 'spectrum.waterfall.maps.viridis',
  heat: 'spectrum.waterfall.maps.heat',
  grayscale: 'spectrum.waterfall.maps.grayscale',
} as const satisfies Record<ColorMapName, string>;

const PALETTE_KEYS = {
  receiver: 'spectrum.display.palettes.receiver',
  theme: 'spectrum.display.palettes.theme',
  custom: 'spectrum.display.palettes.custom',
} as const satisfies Record<PaletteName, string>;

const PRESET_KEYS = {
  off: 'spectrum.display.smoothingPresets.off',
  light: 'spectrum.display.smoothingPresets.light',
  medium: 'spectrum.display.smoothingPresets.medium',
  strong: 'spectrum.display.smoothingPresets.strong',
  custom: 'spectrum.display.smoothingPresets.custom',
} as const satisfies Record<SmoothingPreset | 'custom', string>;

const COLOR_KEYS = {
  background: 'spectrum.display.colors.background',
  grid: 'spectrum.display.colors.grid',
  label: 'spectrum.display.colors.label',
  trace: 'spectrum.display.colors.trace',
  fill: 'spectrum.display.colors.fill',
} as const satisfies Record<keyof CustomColors, string>;

const RATE_CHOICES = [1, 2, 5, 10, 15, 20, 30, 60];

/** Powers of two from the smallest to the largest FFT the platform allows. */
function fftSizes(min: number, max: number): number[] {
  const sizes: number[] = [];
  for (let size = 1; size <= max; size *= 2) {
    if (size >= min) sizes.push(size);
  }
  return sizes;
}

/** Options of a select, always including the value in force even if it is not a usual choice. */
function withCurrent(choices: readonly number[], current: number): number[] {
  return choices.includes(current) ? [...choices] : [...choices, current].sort((a, b) => a - b);
}

function steps(from: number, to: number, step: number): number[] {
  const values: number[] = [];
  for (let value = from; value <= to; value += step) values.push(value);
  return values;
}

type TabName = 'spectrum' | 'waterfall' | 'analysis' | 'peak';

/** The rows of the waterfall history, read twice a second (the history changes at the pace of the frames). */
function HistoryCount({ history }: { readonly history: WaterfallHistory }) {
  const { t, formatNumber } = useI18n();
  const [rows, setRows] = useState(history.length);
  useEffect(() => {
    const timer = setInterval(() => {
      setRows(history.length);
    }, 500);
    return () => {
      clearInterval(timer);
    };
  }, [history]);
  return (
    <dl className="waterfall-readout">
      <div>
        <dt>{t('spectrum.waterfall.rows')}</dt>
        <dd>{t('spectrum.waterfall.rowsOf', { rows: formatNumber(rows), limit: formatNumber(history.capacity) })}</dd>
      </div>
    </dl>
  );
}

interface DisplayDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly settings: DisplaySettings;
  readonly onChange: (change: Partial<DisplaySettings>) => void;
  readonly history: WaterfallHistory;
  /** The spectrum settings of the station, or null while read; changed only with `spectrum.control`. */
  readonly spectrum: SpectrumInfo | null;
  readonly canSpectrum: boolean;
  readonly reconfigure: Command<[Partial<SpectrumConfig>], SpectrumInfo>;
  readonly onSpectrumChange: (change: Partial<SpectrumConfig>) => void;
  readonly onSpectrumChanged: (info: SpectrumInfo) => void;
  readonly services: SpectrumServices;
  readonly deviceId: string;
  readonly noiseFloorDb: number | null;
  readonly hold: PeakHold;
  readonly holdEnabled: boolean;
  readonly onHoldEnabledChange: (enabled: boolean) => void;
}

/**
 * The display options of the spectrum and the waterfall in one dialog with tabs: the colors, the scale and the
 * smoothing of the trace, the waterfall map, levels and speed (kept in this browser), the analysis settings of the
 * station (FFT, window, rate, averaging: shared with every screen) and the peak hold.
 */
export function DisplayDialog(props: DisplayDialogProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const { settings, onChange } = props;
  const [tab, setTab] = useState<TabName>('spectrum');
  const tabs = useMemo(
    () => [
      { id: 'spectrum', label: t('spectrum.display.tabs.spectrum') },
      { id: 'waterfall', label: t('spectrum.display.tabs.waterfall') },
      ...(props.canSpectrum ? [{ id: 'analysis', label: t('spectrum.display.tabs.analysis') }] : []),
      { id: 'peak', label: t('spectrum.display.tabs.peak') },
    ],
    [t, props.canSpectrum],
  );
  const preset = presetOf(settings.smoothing);
  const levelOption = (level: number) => (
    <option key={level} value={level}>
      {t('spectrum.units.dbfs', { value: formatNumber(level) })}
    </option>
  );
  const colorBar = useMemo(() => {
    const table = colorTable(settings.colorMap);
    const stops = [0, 64, 128, 192, 255].map((index, position) => `${cssColorOf(table[index] ?? 0)} ${String(position * 25)}%`);
    return `linear-gradient(to right, ${stops.join(', ')})`;
  }, [settings.colorMap]);

  const spectrumTab: ReactNode = (
    <div className="spectrum-dialog-section">
      <div className="form-grid">
        <Field label={t('spectrum.display.palette')}>
          {(control) => (
            <Select
              {...control}
              value={settings.palette}
              onChange={(event) => {
                onChange({ palette: event.target.value as PaletteName });
              }}
            >
              {PALETTES.map((name) => (
                <option key={name} value={name}>
                  {t(PALETTE_KEYS[name])}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <div className="spectrum-dialog-switch">
          <Switch
            label={t('spectrum.display.fill')}
            checked={settings.fill}
            onChange={(event) => {
              onChange({ fill: event.target.checked });
            }}
          />
        </div>
      </div>
      {settings.palette === 'custom' && (
        <div className="spectrum-colors">
          {(Object.keys(COLOR_KEYS) as (keyof CustomColors)[]).map((name) => (
            <Field key={name} label={t(COLOR_KEYS[name])}>
              {(control) => (
                <input
                  {...control}
                  type="color"
                  className="spectrum-color-input"
                  value={settings.customColors[name]}
                  onChange={(event) => {
                    onChange({ customColors: { ...settings.customColors, [name]: event.target.value } });
                  }}
                />
              )}
            </Field>
          ))}
        </div>
      )}
      <div className="form-grid">
        <Field label={t('spectrum.controls.reference')} help={t('spectrum.controls.referenceHelp')}>
          {(control) => (
            <Select
              {...control}
              value={settings.scale.referenceDb}
              onChange={(event) => {
                onChange({ scale: { ...settings.scale, referenceDb: Number(event.target.value) }, scaleChosen: true });
              }}
            >
              {withCurrent(steps(REFERENCE_LIMITS.min, REFERENCE_LIMITS.max, 10), settings.scale.referenceDb)
                .sort((a, b) => b - a)
                .map(levelOption)}
            </Select>
          )}
        </Field>
        <Field label={t('spectrum.controls.range')}>
          {(control) => (
            <Select
              {...control}
              value={settings.scale.rangeDb}
              onChange={(event) => {
                onChange({ scale: { ...settings.scale, rangeDb: Number(event.target.value) }, scaleChosen: true });
              }}
            >
              {withCurrent(steps(RANGE_LIMITS.min, RANGE_LIMITS.max, 10), settings.scale.rangeDb).map((range) => (
                <option key={range} value={range}>
                  {t('spectrum.units.db', { value: formatNumber(range) })}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t('spectrum.display.smoothing')} help={t('spectrum.display.smoothingHelp')}>
          {(control) => (
            <Select
              {...control}
              value={preset}
              onChange={(event) => {
                const name = event.target.value as SmoothingPreset | 'custom';
                if (name !== 'custom') onChange({ smoothing: SMOOTHING_PRESETS[name] });
              }}
            >
              {(Object.keys(PRESET_KEYS) as (SmoothingPreset | 'custom')[])
                .filter((name) => name !== 'custom' || preset === 'custom')
                .map((name) => (
                  <option key={name} value={name}>
                    {t(PRESET_KEYS[name])}
                  </option>
                ))}
            </Select>
          )}
        </Field>
      </div>
      <div className="form-grid">
        {(['attackMs', 'decayMs'] as const).map((name) => (
          <Field
            key={name}
            label={t(name === 'attackMs' ? 'spectrum.display.attack' : 'spectrum.display.decay')}
            help={t('spectrum.units.ms', { value: formatNumber(settings.smoothing[name]) })}
          >
            {(control) => (
              <input
                {...control}
                type="range"
                className="spectrum-range-input"
                min={SMOOTHING_LIMITS.min}
                max={SMOOTHING_LIMITS.max}
                step={10}
                value={settings.smoothing[name]}
                onChange={(event) => {
                  onChange({ smoothing: { ...settings.smoothing, [name]: Number(event.target.value) } });
                }}
              />
            )}
          </Field>
        ))}
      </div>
      <p className="spectrum-note">{t('spectrum.display.localNote')}</p>
    </div>
  );

  const waterfallTab: ReactNode = (
    <div className="spectrum-dialog-section">
      <div className="form-grid">
        <Field label={t('spectrum.waterfall.colorMap')}>
          {(control) => (
            <Select
              {...control}
              value={settings.colorMap}
              onChange={(event) => {
                onChange({ colorMap: event.target.value as ColorMapName });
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
        <div className="spectrum-dialog-switch">
          <Switch
            label={t('spectrum.display.followScale')}
            help={t('spectrum.display.followScaleHelp')}
            checked={settings.levelsFollowScale}
            onChange={(event) => {
              onChange({ levelsFollowScale: event.target.checked });
            }}
          />
        </div>
      </div>
      <div className="spectrum-color-bar" style={{ backgroundImage: colorBar }} aria-hidden="true" />
      <div className="form-grid">
        <Field label={t('spectrum.waterfall.minLevel')} help={t('spectrum.waterfall.levelHelp')}>
          {(control) => (
            <Select
              {...control}
              value={settings.levels.minDb}
              disabled={settings.levelsFollowScale}
              onChange={(event) => {
                onChange({ levels: clampRange({ ...settings.levels, minDb: Number(event.target.value) }, 'min'), scaleChosen: true });
              }}
            >
              {withCurrent(steps(LEVEL_LIMITS.min, LEVEL_LIMITS.max - MIN_LEVEL_SPAN_DB, 5), settings.levels.minDb).map(levelOption)}
            </Select>
          )}
        </Field>
        <Field label={t('spectrum.waterfall.maxLevel')}>
          {(control) => (
            <Select
              {...control}
              value={settings.levels.maxDb}
              disabled={settings.levelsFollowScale}
              onChange={(event) => {
                onChange({ levels: clampRange({ ...settings.levels, maxDb: Number(event.target.value) }, 'max'), scaleChosen: true });
              }}
            >
              {withCurrent(steps(LEVEL_LIMITS.min + MIN_LEVEL_SPAN_DB, LEVEL_LIMITS.max, 5), settings.levels.maxDb).map(levelOption)}
            </Select>
          )}
        </Field>
        <Field label={t('spectrum.waterfall.rowRate')} help={t('spectrum.waterfall.rowRateHelp')}>
          {(control) => (
            <Select
              {...control}
              value={settings.rowsPerSecond}
              onChange={(event) => {
                onChange({ rowsPerSecond: Number(event.target.value) });
              }}
            >
              {ROW_RATE_CHOICES.map((rate) => (
                <option key={rate} value={rate}>
                  {rate === 0 ? t('spectrum.display.everyFrame') : t('spectrum.units.fps', { value: formatNumber(rate) })}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t('spectrum.display.lineHeight')} help={t('spectrum.display.lineHeightHelp')}>
          {(control) => (
            <Select
              {...control}
              value={settings.lineHeight}
              onChange={(event) => {
                onChange({ lineHeight: Number(event.target.value) });
              }}
            >
              {LINE_HEIGHT_CHOICES.map((height) => (
                <option key={height} value={height}>
                  {t('spectrum.display.lineHeightValue', { value: formatNumber(height) })}
                </option>
              ))}
            </Select>
          )}
        </Field>
      </div>
      <HistoryCount history={props.history} />
      <div className="spectrum-actions">
        <Button
          onClick={() => {
            props.history.clear();
          }}
        >
          <Icon icon={Trash2} />
          {t('spectrum.waterfall.clear')}
        </Button>
      </div>
      <p className="spectrum-note">{t('spectrum.display.localNote')}</p>
    </div>
  );

  const spectrum = props.spectrum;
  const analysisTab: ReactNode = (
    <div className="spectrum-dialog-section">
      {spectrum !== null && (
        <div className="form-grid">
          <Field label={t('spectrum.controls.fftSize')} help={t('spectrum.controls.fftHelp')}>
            {(control) => (
              <Select
                {...control}
                value={spectrum.config.fftSize}
                disabled={props.reconfigure.pending}
                onChange={(event) => {
                  props.onSpectrumChange({ fftSize: Number(event.target.value) });
                }}
              >
                {withCurrent(fftSizes(spectrum.limits.fftSizeMin, spectrum.limits.fftSizeMax), spectrum.config.fftSize).map((size) => (
                  <option key={size} value={size}>
                    {formatNumber(size)}
                  </option>
                ))}
              </Select>
            )}
          </Field>
          <Field label={t('spectrum.controls.window')}>
            {(control) => (
              <Select
                {...control}
                value={spectrum.config.window}
                disabled={props.reconfigure.pending}
                onChange={(event) => {
                  props.onSpectrumChange({ window: event.target.value });
                }}
              >
                {spectrum.limits.windows.map((name) => (
                  <option key={name} value={name}>
                    {name}
                  </option>
                ))}
              </Select>
            )}
          </Field>
          <Field label={t('spectrum.controls.rate')} help={t('spectrum.controls.rateHelp')}>
            {(control) => (
              <Select
                {...control}
                value={spectrum.config.framesPerSecond}
                disabled={props.reconfigure.pending}
                onChange={(event) => {
                  props.onSpectrumChange({ framesPerSecond: Number(event.target.value) });
                }}
              >
                {withCurrent(
                  RATE_CHOICES.filter((rate) => rate <= spectrum.limits.maxFramesPerSecond),
                  spectrum.config.framesPerSecond,
                ).map((rate) => (
                  <option key={rate} value={rate}>
                    {t('spectrum.units.fps', { value: formatNumber(rate) })}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        </div>
      )}
      {props.reconfigure.error !== null && (
        <Alert tone="error" title={t('spectrum.controls.fftRefused')}>
          {presentApiError(props.reconfigure.error, i18n).message}
        </Alert>
      )}
      <p className="spectrum-note">{t('spectrum.controls.sharedNote')}</p>
      <AverageCard
        services={props.services}
        deviceId={props.deviceId}
        spectrum={spectrum}
        onChanged={props.onSpectrumChanged}
        noiseFloorDb={props.noiseFloorDb}
      />
    </div>
  );

  return (
    <Modal open={props.open} title={t('spectrum.display.title')} closeLabel={t('spectrum.display.close')} onClose={props.onClose} size="large">
      <div className="spectrum-dialog">
        <Tabs
          label={t('spectrum.display.title')}
          idPrefix="spectrum-display"
          items={tabs}
          selected={tab}
          onSelect={(id) => {
            setTab(id as TabName);
          }}
        />
        <TabPanel idPrefix="spectrum-display" id="spectrum" selected={tab === 'spectrum'}>
          {spectrumTab}
        </TabPanel>
        <TabPanel idPrefix="spectrum-display" id="waterfall" selected={tab === 'waterfall'}>
          {waterfallTab}
        </TabPanel>
        {props.canSpectrum && (
          <TabPanel idPrefix="spectrum-display" id="analysis" selected={tab === 'analysis'}>
            {analysisTab}
          </TabPanel>
        )}
        <TabPanel idPrefix="spectrum-display" id="peak" selected={tab === 'peak'}>
          <PeakHoldCard hold={props.hold} enabled={props.holdEnabled} onEnabledChange={props.onHoldEnabledChange} />
        </TabPanel>
      </div>
    </Modal>
  );
}
