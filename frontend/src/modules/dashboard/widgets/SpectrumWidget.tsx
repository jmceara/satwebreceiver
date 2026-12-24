// SPDX-License-Identifier: GPL-3.0-or-later

import { AudioWaveform } from 'lucide-react';
import { useEffect, useMemo, useState } from 'react';
import { Link } from 'react-router';

import type { SpectrumFrame } from '../../../api/spectrumFrame';
import type { SdrDevice } from '../../../api/types';
import { EmptyState } from '../../../components/EmptyState';
import { ErrorBlock } from '../../../components/ErrorBlock';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { PlotView } from '../../../components/plotView';
import { SpectrumCanvas } from '../../../components/SpectrumCanvas';
import { WaterfallCanvas } from '../../../components/WaterfallCanvas';
import { WaterfallHistory } from '../../../components/waterfallPlot';
import { useI18n } from '../../../i18n/useI18n';
import type { WidgetProps } from '../../../shared/widgets/types';
import { useSdrDevices } from '../../sdr/useSdrDevices';
import { autoScale, useDisplaySettings, waterfallLevels } from '../../spectrum/displaySettings';
import { PeakHold } from '../../spectrum/peakHold';
import { useSpectrumStream } from '../../spectrum/useSpectrumStream';
import { useWidgetServices } from './services';

function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/**
 * The spectrum of a receiver that is already open. It only reads the frames: it never connects, tunes or configures a
 * receiver (ADR-044 decision 5). The display settings are the ones of the Spectrum Analyzer.
 */
function Live({ device, view: mode, editing }: { readonly device: SdrDevice; readonly view: string; readonly editing: boolean }) {
  const { t, formatNumber } = useI18n();
  const { language } = useI18n();
  const { content } = useWidgetServices();
  const [display] = useDisplaySettings();
  const [history] = useState(() => new WaterfallHistory());
  const [hold] = useState(() => new PeakHold());
  const [view] = useState(() => new PlotView());
  const [fit, setFit] = useState<ReturnType<typeof autoScale> | null>(null);
  const showWaterfall = mode !== 'trace' && mode !== 'peak-hold';
  const { frameRef, readout } = useSpectrumStream(content.socket, device.id, !editing, undefined, (frame: SpectrumFrame) => {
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

  return (
    <div className="spectrum-widget">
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
        </div>
        {showWaterfall && (
          <WaterfallCanvas
            history={history}
            colorMap={display.colorMap}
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
          />
        )}
      </div>
      <p className="spectrum-widget-state" role="status">
        {t(`spectrum.stream.${readout.state}`)}
        {readout.centerHz !== null && ` · ${t('spectrum.units.mhz', { value: format(readout.centerHz / 1e6, 3) })}`}
      </p>
    </div>
  );
}

/** The spectrum and waterfall of the receiver that is open, as a widget (task 409). */
export default function SpectrumWidget({ options, editing }: WidgetProps) {
  const { t } = useI18n();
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
  return <Live key={device.id} device={device} view={String(options['view'] ?? 'trace-waterfall')} editing={editing} />;
}
