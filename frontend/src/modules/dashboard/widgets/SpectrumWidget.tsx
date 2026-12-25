// SPDX-License-Identifier: GPL-3.0-or-later

import { AudioWaveform } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { Link } from 'react-router';

import type { SpectrumFrame } from '../../../api/spectrumFrame';
import type { SdrDevice } from '../../../api/types';
import { Button } from '../../../components/Button';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { PlotView } from '../../../components/plotView';
import { SpectrumCanvas } from '../../../components/SpectrumCanvas';
import { WaterfallCanvas } from '../../../components/WaterfallCanvas';
import { DEFAULT_PALETTE } from '../../../components/spectrumPalette';
import { DEFAULT_COLOR_MAP, WaterfallHistory } from '../../../components/waterfallPlot';
import { useI18n } from '../../../i18n/useI18n';
import { WidgetHead } from '../../../shared/widgets/headSlots';
import { useDashboardLook } from '../../../shared/widgets/look';
import { usePageActions } from '../../../shared/widgets/pageActions';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useSdrDevices } from '../../sdr/useSdrDevices';
import { autoScale, useDisplaySettings, waterfallLevels } from '../../spectrum/displaySettings';
import { PeakHold } from '../../spectrum/peakHold';
import { useSpectrumStream } from '../../spectrum/useSpectrumStream';
import { usePageData } from '../data/PageData';
import { useWidgetServices } from './services';
import { useOnScreen } from './useOnScreen';

function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/**
 * The spectrum of a receiver that is already open. It only reads the frames: it never connects, tunes or configures a
 * receiver (ADR-044 decision 5). The display settings are the ones of the Spectrum Analyzer. The station runs an FFT over the
 * samples of the receiver while somebody follows them, so they are followed only while the widget is on the screen and the page
 * is not paused.
 */
function Live({ device, view: mode, editing }: { readonly device: SdrDevice; readonly view: string; readonly editing: boolean }) {
  const { t, formatNumber } = useI18n();
  const { language } = useI18n();
  const { content } = useWidgetServices();
  const { paused } = usePageData();
  const [box, setBox] = useState<HTMLDivElement | null>(null);
  const onScreen = useOnScreen(box);
  const [stored] = useDisplaySettings();
  const chain = useDashboardLook() === 'chain';
  // Style C draws in its own colours, until the person picks others in the Spectrum Analyzer.
  const own = chain && stored.palette === DEFAULT_PALETTE && stored.colorMap === DEFAULT_COLOR_MAP;
  const display = own ? { ...stored, palette: 'theme' as const } : stored;
  const [history] = useState(() => new WaterfallHistory());
  const [hold] = useState(() => new PeakHold());
  const [view] = useState(() => new PlotView());
  const [fit, setFit] = useState<ReturnType<typeof autoScale> | null>(null);
  const showWaterfall = mode !== 'trace' && mode !== 'peak-hold';
  const { frameRef, readout } = useSpectrumStream(content.socket, device.id, onScreen && !paused && !editing, undefined, (frame: SpectrumFrame) => {
    history.push(frame);
    if (hold.collecting) hold.update(frame);
    setFit((current) => current ?? autoScale(frame));
  });
  useEffect(() => {
    history.setRowsPerSecond(display.rowsPerSecond);
  }, [history, display.rowsPerSecond]);
  useEffect(() => {
    hold.start(mode === 'peak-hold');
  }, [hold, mode]);

  const chosen = display.scaleChosen || fit === null;
  const scale = chosen ? display.scale : fit.scale;
  const levels = chosen ? waterfallLevels(display) : fit.levels;
  const format = useMemo(
    () => (value: number, digits: number) => formatNumber(value, { minimumFractionDigits: digits, maximumFractionDigits: digits }),
    [formatNumber],
  );
  const formatClock = useMemo(() => {
    const clock = new Intl.DateTimeFormat(language, { hour: '2-digit', minute: '2-digit', second: '2-digit', hourCycle: 'h23' });
    return (micros: number) => clock.format(new Date(micros / 1000));
  }, [language]);
  const name = device.model ?? device.id;
  const occupied = chain ? (readout.quality?.occupiedBandwidthHz ?? null) : null;
  const showsBand = occupied !== null && readout.quality !== null && readout.spanHz !== null && readout.centerHz !== null;

  return (
    <div ref={setBox} className="spectrum-widget">
      <div className="spectrum-stack">
        <div className="spectrum-plot-wrap">
          <SpectrumCanvas
            frameRef={frameRef}
            scale={scale}
            smoothing={display.smoothing}
            palette={display.palette}
            customColors={display.customColors}
            fill={display.fill}
            view={view}
            peak={mode === 'peak-hold' ? hold : null}
            fallbackWindow={null}
            label={t('spectrum.plot.label', { device: name })}
            frequencyUnit={t('spectrum.axis.frequencyUnit')}
            powerUnit={t('spectrum.axis.powerUnit')}
            formatNumber={format}
          />
          {showsBand && (
            <div className="spectrum-band" aria-hidden="true">
              <i style={{ left: `${String(((readout.quality.bandCenterHz - occupied / 2 - readout.centerHz) / readout.spanHz + 0.5) * 100)}%`, width: `${String((occupied / readout.spanHz) * 100)}%` }} />
            </div>
          )}
        </div>
        {showWaterfall && (
          <div className="waterfall-frame"><WaterfallCanvas
            history={history}
            colorMap={own ? 'station' : display.colorMap}
            range={levels}
            lineHeight={display.lineHeight}
            view={view}
            palette={display.palette}
            customColors={display.customColors}
            fallbackWindow={null}
            label={t('spectrum.waterfall.label', { device: name })}
            frequencyUnit={t('spectrum.axis.frequencyUnit')}
            formatNumber={format}
            formatClock={formatClock}
          /></div>
        )}
      </div>
      <p className="spectrum-widget-state" role="status">
        {(!chain || readout.state !== 'live') && t(`spectrum.stream.${readout.state}`)}
        {chain && readout.centerHz !== null ? (
          <>
            <span>
              {t('chain.spectrum.center')} <b>{t('spectrum.units.mhz', { value: format(readout.centerHz / 1e6, 3) })}</b>
            </span>
            {readout.peakDb !== null && <span>{t('chain.spectrum.peak', { value: format(readout.peakDb, 1) })}</span>}
            {showsBand && <span>{t('chain.spectrum.band', { value: format(occupied / 1e6, 2) })}</span>}
          </>
        ) : (
          readout.centerHz !== null && ` · ${t('spectrum.units.mhz', { value: format(readout.centerHz / 1e6, 3) })}`
        )}
      </p>
    </div>
  );
}

/** The spectrum and waterfall of the receiver that is open, as a widget (task 409). */
export default function SpectrumWidget({ id, options, editing }: WidgetProps) {
  const { t } = useI18n();
  const actions = usePageActions();
  const chain = useDashboardLook() === 'chain';
  const [mode, setMode] = useState(() => String(options['view'] ?? 'trace-waterfall'));
  const view = chain ? mode : String(options['view'] ?? 'trace-waterfall');
  const choose = (next: string) => {
    setMode(next);
    actions?.saveOptions(id, { view: next });
  };
  const { content } = useWidgetServices();
  const devices = useSdrDevices(content);
  if (devices.status === 'loading') return <LoadingIndicator />;
  if (devices.status === 'error') return <ErrorBlock error={devices.error} onRetry={devices.reload} />;
  const device = devices.list.devices.find((entry) => entry.detected && isOpen(entry));
  if (device === undefined) {
    return (
      <EmptyState
        icon={AudioWaveform}
        title={t('spectrumWidget.noneTitle')}
        action={
          <Link className="button button-secondary" to="/spectrum-analyzer">
            {t('spectrumWidget.open')}
          </Link>
        }
      >
        {t('spectrumWidget.noneText')}
      </EmptyState>
    );
  }
  return (
    <>
      {chain && (
        <WidgetHead place="extras">
          <div className="chain-segment" role="group" aria-label={t('chain.spectrum.view')}>
            {(['trace', 'trace-waterfall'] as const).map((value) => (
              <button
                key={value}
                type="button"
                aria-pressed={view === value}
                onClick={() => {
                  choose(value);
                }}
              >
                {t(value === 'trace' ? 'widgets.options.choice.trace' : 'widgets.options.choice.traceWaterfall')}
              </button>
            ))}
          </div>
          <Button
            aria-pressed={view === 'peak-hold'}
            onClick={() => {
              choose(view === 'peak-hold' ? 'trace' : 'peak-hold');
            }}
          >
            {t('widgets.options.choice.peakHold')}
          </Button>
        </WidgetHead>
      )}
      <Live key={device.id} device={device} view={view} editing={editing} />
    </>
  );
}
