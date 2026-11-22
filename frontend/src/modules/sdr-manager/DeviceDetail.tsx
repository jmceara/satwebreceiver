// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import { useCan } from '../../app/permissions';
import { presentApiError } from '../../api/present';
import type { SdrCapabilities, SdrCapabilitiesSource, SdrDevice, SdrDeviceStatus, SdrSampleLoss } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { describeSet, UnsupportedValue } from '../configuration/SdrDeviceForm';
import { gainModes } from '../configuration/sdrEntry';
import { RemoteLive } from '../sdr/remote';
import { DeviceStateBadge, deviceTitle } from '../sdr/SdrDeviceList';
import { useCommand } from '../spectrum/useCommand';
import { useDeviceStatus } from '../spectrum/useDeviceStatus';
import { ControlsCard } from './ControlsCard';
import type { SdrManagerServices } from './services';

/** Whether the device is open: connected, or connected and streaming. */
export function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

interface DeviceDetailProps {
  readonly services: SdrManagerServices;
  readonly device: SdrDevice;
}

/** The detail of one device: its status, what it supports and, once it is open, its controls. */
export function DeviceDetail({ services, device }: DeviceDetailProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const lifecycle = device.availability.lifecycle;
  const status = useDeviceStatus(services, device.id, lifecycle);
  const { api } = services;
  // The capabilities are read again when the device opens or closes: a driver reports the real ones once it is open.
  const load = useCallback(
    (signal: AbortSignal) => api.getSdrCapabilities(device.id, { signal }),
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, device.id, lifecycle],
  );
  const capabilities = useRequest(load);
  const canControl = useCan('sdr.control');
  const probe = useCommand(() => api.probeSdrDevice(device.id));
  const [shown, known] = [capabilities.data, capabilities.data?.capabilities ?? null];

  return (
    <section className="sdrm-detail" aria-labelledby="sdrm-detail-title">
      <h3 id="sdrm-detail-title" className="sdr-heading">
        {t('sdrManager.detail.title', { name: deviceTitle(device, t('sdr.card.unknownModel')) })}
      </h3>
      {status.status === 'loading' && <LoadingIndicator />}
      {status.status === 'error' && <ErrorBlock error={status.error} onRetry={status.reload} />}
      {status.status === 'ready' && <StatusCard device={device} status={status.value} />}

      {capabilities.status === 'error' && <ErrorBlock error={capabilities.error} onRetry={capabilities.reload} />}
      {capabilities.status !== 'error' && shown !== null && known === null && (
        <Card>
          <CardHeader title={t('sdrManager.capabilities.title')} />
          <CardBody>
            <Alert tone="attention" title={t('sdrManager.capabilities.unknownTitle')}>
              {t('sdrManager.capabilities.unknown')}
            </Alert>
            {canControl && device.detected && device.availability.owner === null && !isOpen(device) && (
              <div className="sdrm-actions">
                <Button
                  disabled={probe.pending}
                  onClick={() => {
                    void probe.run().then((answer) => {
                      if (answer !== null) capabilities.reload();
                    });
                  }}
                >
                  {probe.pending ? t('sdr.form.probing') : t('sdr.form.probe')}
                </Button>
                {probe.error !== null && <p className="field-error">{presentApiError(probe.error, i18n).message}</p>}
              </div>
            )}
          </CardBody>
        </Card>
      )}
      {capabilities.status === 'loading' && shown === null && <LoadingIndicator />}
      {known !== null && <CapabilitiesCard capabilities={known} source={shown?.source ?? 'unknown'} />}

      {canControl && known !== null && status.status === 'ready' && isOpen(device) && (
        <ControlsCard
          services={services}
          device={device}
          status={status.value}
          capabilities={known}
          onStatus={status.accept}
        />
      )}
      {canControl && !isOpen(device) && device.detected && (
        <Alert tone="info">{t('sdrManager.controls.connectFirst')}</Alert>
      )}
    </section>
  );
}

function StatusCard({ device, status }: { readonly device: SdrDevice; readonly status: SdrDeviceStatus }) {
  const { t, formatNumber } = useI18n();
  const temperature = status.temperature;
  const loss = status.sampleLoss;
  const open = isOpen(device);
  return (
    <Card>
      <CardHeader title={t('sdrManager.status.title')} />
      <CardBody>
        <RemoteLive device={device} status={status} />
        <dl className="sdrm-facts">
          <div>
            <dt>{t('sdrManager.status.state')}</dt>
            <dd>
              <DeviceStateBadge device={device} />
            </dd>
          </div>
          <div>
            <dt>{t('sdrManager.status.manufacturer')}</dt>
            <dd>{device.manufacturer === null || device.manufacturer === '' ? <Value value={null} /> : device.manufacturer}</dd>
          </div>
          <div>
            <dt>{t('sdrManager.status.serial')}</dt>
            <dd>{device.serial === null ? t('sdr.card.noSerial') : <code>{device.serial}</code>}</dd>
          </div>
          <div>
            <dt>{t('sdrManager.status.firmware')}</dt>
            <dd>{device.firmware ?? <Value value={null} />}</dd>
          </div>
          <div>
            <dt>{t('sdrManager.status.owner')}</dt>
            <dd>
              {device.availability.owner === null ? t('sdrManager.status.noOwner') : device.availability.owner.pipeline}
            </dd>
          </div>
          <div>
            <dt>{t('sdrManager.status.temperature')}</dt>
            <dd>
              {!open ? (
                <Value value={null} />
              ) : temperature === undefined || temperature.supported === false ? (
                <UnsupportedValue id="sdrm-temperature-unsupported" />
              ) : (
                <Value value={temperature.valueC} unit="°C" />
              )}
            </dd>
          </div>
          <div>
            <dt>{t('sdrManager.status.sampleLoss')}</dt>
            <dd>
              {!open ? (
                <Value value={null} />
              ) : loss === null || loss === undefined ? (
                <UnsupportedValue id="sdrm-loss-unsupported" />
              ) : (
                <ul className="sdr-facts">
                  {loss.map((entry) => (
                    <li key={entry.origin}>
                      {lossText(entry, t, formatNumber)}
                    </li>
                  ))}
                </ul>
              )}
            </dd>
          </div>
        </dl>
        {status.lastError !== null && status.lastError !== undefined && (
          <p className="sdrm-note" lang="en">
            {t('sdrManager.status.lastError', { error: status.lastError })}
          </p>
        )}
      </CardBody>
    </Card>
  );
}

function lossText(
  entry: SdrSampleLoss,
  t: ReturnType<typeof useI18n>['t'],
  formatNumber: (value: number) => string,
): string {
  const origin = t(`sdrManager.status.loss.${entry.origin}`);
  return entry.origin === 'notObservable'
    ? origin
    : t('sdrManager.status.lossCount', { origin, events: formatNumber(entry.events), samples: formatNumber(entry.samples) });
}

function CapabilitiesCard({
  capabilities,
  source,
}: {
  readonly capabilities: SdrCapabilities;
  readonly source: SdrCapabilitiesSource;
}) {
  const { t, formatNumber } = useI18n();
  const hz = (value: number) => t('sdr.units.hz', { value: formatNumber(value) });
  const rate = (value: number) => t('sdr.units.sps', { value: formatNumber(value) });
  const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });
  const { gain } = capabilities;
  const hasGain = gainModes(gain).length > 0;
  return (
    <Card>
      <CardHeader title={t('sdrManager.capabilities.title')} />
      <CardBody>
        <p className="sdrm-note">{t(`sdrManager.capabilities.source.${source}`)}</p>
        <dl className="sdrm-facts">
          <div>
            <dt>{t('sdr.form.frequency')}</dt>
            <dd>{describeSet(capabilities.frequencies, hz)}</dd>
          </div>
          <div>
            <dt>{t('sdr.form.sampleRate')}</dt>
            <dd>{describeSet(capabilities.sampleRates, rate)}</dd>
          </div>
          <div>
            <dt>{t('sdr.form.bandwidth')}</dt>
            <dd>
              {capabilities.bandwidths === null ? (
                <UnsupportedValue id="sdrm-cap-bandwidth" />
              ) : (
                describeSet(capabilities.bandwidths, hz)
              )}
            </dd>
          </div>
          <div>
            <dt>{t('sdr.form.gain')}</dt>
            <dd>
              {!hasGain ? (
                <UnsupportedValue id="sdrm-cap-gain" />
              ) : (
                <ul className="sdr-facts">
                  {gain.overall !== null && <li>{t('sdrManager.capabilities.overall', { values: describeSet(gain.overall, db) })}</li>}
                  {gain.stages.map((stage) => (
                    <li key={stage.name}>
                      {stage.scale.kind === 'decibels'
                        ? t('sdrManager.capabilities.stageDb', { stage: stage.name, values: describeSet(stage.scale.values, db) })
                        : t('sdrManager.capabilities.stageIndex', { stage: stage.name, max: formatNumber(stage.scale.max) })}
                    </li>
                  ))}
                  {gain.presets.map((preset) => (
                    <li key={preset.name}>
                      {t('sdrManager.capabilities.preset', { preset: preset.name, max: formatNumber(preset.maxIndex) })}
                    </li>
                  ))}
                </ul>
              )}
            </dd>
          </div>
          <div>
            <dt>{t('sdr.form.agc')}</dt>
            <dd>
              {capabilities.agcModes.length === 0 ? (
                <UnsupportedValue id="sdrm-cap-agc" />
              ) : (
                capabilities.agcModes.join(', ')
              )}
            </dd>
          </div>
          <div>
            <dt>{t('sdr.form.biasTee')}</dt>
            <dd>
              {capabilities.biasTee.supported ? t('sdrManager.capabilities.biasSupported') : <UnsupportedValue id="sdrm-cap-bias" />}
            </dd>
          </div>
          <div>
            <dt>{t('sdrManager.capabilities.temperatureSensor')}</dt>
            <dd>
              {capabilities.temperatureSensor ? t('sdrManager.capabilities.present') : <UnsupportedValue id="sdrm-cap-temperature" />}
            </dd>
          </div>
        </dl>
      </CardBody>
    </Card>
  );
}
