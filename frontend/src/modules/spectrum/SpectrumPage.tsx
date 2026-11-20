// SPDX-License-Identifier: GPL-3.0-or-later

import { AudioWaveform } from 'lucide-react';
import { useState } from 'react';

import { api, socket } from '../../api';
import type { SdrDevice } from '../../api/types';
import { useCan } from '../../app/permissions';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { EmptyState } from '../../components/EmptyState';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { useI18n } from '../../i18n/useI18n';
import { PageHeader } from '../../layout/PageHeader';
import { DeviceStateBadge, deviceTitle } from '../sdr/SdrDeviceList';
import { useSdrDevices } from '../sdr/useSdrDevices';
import { AnalyzerCard } from './AnalyzerCard';
import { ConstellationPanel } from './ConstellationPanel';
import { ConnectCard, FirstConfigCard } from './SetupCards';
import type { NamedMarker } from './markers';
import type { SpectrumServices } from './services';
import { useDeviceStatus } from './useDeviceStatus';

const APPLICATION_SERVICES: SpectrumServices = { api, socket };

function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/** The device that gets the screen first: the one a pipeline or the operator already opened. */
function defaultDevice(devices: readonly SdrDevice[]): SdrDevice | null {
  return devices.find(isOpen) ?? devices[0] ?? null;
}

/** What the screen shows for the chosen device: connect it, configure it, or watch it. */
function DeviceSection({
  services,
  device,
  profileMarkers,
}: {
  readonly services: SpectrumServices;
  readonly device: SdrDevice;
  readonly profileMarkers: readonly NamedMarker[] | undefined;
}) {
  const open = isOpen(device);
  const canControl = useCan('sdr.control');
  const status = useDeviceStatus(services, device.id, device.availability.lifecycle);
  if (!open) return <ConnectCard services={services} device={device} />;
  if (status.status === 'loading') return <LoadingIndicator />;
  if (status.status === 'error') return <ErrorBlock error={status.error} onRetry={status.reload} />;
  if (status.value.settings === null && canControl) {
    return <FirstConfigCard services={services} device={device} onConfigured={status.accept} />;
  }
  return (
    <AnalyzerCard
      services={services}
      device={device}
      status={status.value}
      onStatus={status.accept}
      {...(profileMarkers === undefined ? {} : { profileMarkers })}
    />
  );
}

/**
 * The Spectrum Analyzer: the real-time spectrum of a connected SDR device, drawn from the binary
 * `spectrum.frames` channel, with the frequency, FFT and display controls. It lists only the devices
 * the station detected; with none it says so (nothing is drawn for demonstration, and a simulated
 * device is always labeled as such).
 */
export function SpectrumPage({
  services = APPLICATION_SERVICES,
  title = 'spectrum',
  profileMarkers,
}: {
  readonly services?: SpectrumServices;
  /** The menu entry that opened the page: the spectrum and the waterfall share one screen (one subscription). */
  readonly title?: 'spectrum' | 'waterfall';
  /** The downlink of the selected satellite profile, as named markers; by default they come from the profile selected in the Satellite Manager. */
  readonly profileMarkers?: readonly NamedMarker[];
}) {
  const { t } = useI18n();
  const devices = useSdrDevices(services);
  const [chosen, setChosen] = useState<string | null>(null);

  const header = <PageHeader title={t(title === 'waterfall' ? 'modules.waterfall' : 'modules.spectrumAnalyzer')} subtitle={t('spectrum.intro')} />;
  if (devices.status !== 'ready') {
    return (
      <>
        {header}
        {devices.status === 'error' ? <ErrorBlock error={devices.error} onRetry={devices.reload} /> : <LoadingIndicator />}
      </>
    );
  }
  const detected = devices.list.devices.filter((device) => device.detected);
  const device = detected.find((entry) => entry.id === chosen) ?? defaultDevice(detected);
  if (device === null) {
    return (
      <>
        {header}
        <Card>
          <CardBody>
            <EmptyState icon={AudioWaveform} title={t('spectrum.emptyTitle')}>
              {t('spectrum.emptyText')}
            </EmptyState>
          </CardBody>
        </Card>
      </>
    );
  }

  return (
    <>
      {header}
      <div className="spectrum-layout">
        <div className="spectrum-device-bar">
          <Field label={t('spectrum.device.label')}>
            {(control) => (
              <Select
                {...control}
                value={device.id}
                onChange={(event) => {
                  setChosen(event.target.value);
                }}
              >
                {detected.map((entry) => (
                  <option key={entry.id} value={entry.id}>
                    {deviceTitle(entry, t('sdr.card.unknownModel'))}
                    {entry.serial === null ? '' : ` (${entry.serial})`}
                    {entry.simulated ? ` - ${t('sdr.card.simulated')}` : ''}
                  </option>
                ))}
              </Select>
            )}
          </Field>
          <DeviceStateBadge device={device} />
        </div>
        <DeviceSection key={device.id} services={services} device={device} profileMarkers={profileMarkers} />
        <ConstellationPanel services={services} />
      </div>
    </>
  );
}
