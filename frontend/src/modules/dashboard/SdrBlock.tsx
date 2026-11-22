// SPDX-License-Identifier: GPL-3.0-or-later

import { useEffect, useState } from 'react';
import { Link } from 'react-router';

import type { ApiClient } from '../../api/client';
import type { MonitorSnapshot, SdrAppliedGain, SdrDevice, SdrDeviceStatus, SignalQualityInfo } from '../../api/types';
import { Badge } from '../../components/Badge';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Meter } from '../../components/Meter';
import { StatGrid, StatTile } from '../../components/StatTile';
import { Value } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { ReceivedRate, RemoteBadge, RemoteFacts } from '../sdr/remote';
import { DeviceStateBadge, deviceTitle } from '../sdr/SdrDeviceList';
import { useSdrDevices, type SdrDeviceServices } from '../sdr/useSdrDevices';
import { useDeviceStatus, type DeviceStatusServices } from '../spectrum/useDeviceStatus';

/** What the block needs from the application. */
export interface SdrBlockServices {
  readonly api: SdrDeviceServices['api'] &
    DeviceStatusServices['api'] &
    Pick<ApiClient, 'getSignalQuality'> &
    Partial<Pick<ApiClient, 'getMonitorSnapshot'>>;
  readonly socket: SdrDeviceServices['socket'];
}

/** How often the calculated signal quality is read again while a device is open (there is no channel for it). */
export const QUALITY_POLL_MS = 5000;

/** What the running pipeline measures of the signal: its input level and the MER of the constellation. */
interface PipelineSignal {
  /** Mean input level, dBFS; an estimate. */
  readonly levelDbfs: number | null;
  /** Modulation error ratio, dB; calculated, only while the demodulator is locked. */
  readonly merDb: number | null;
}

function numberOf(snapshot: MonitorSnapshot, name: string): number | null {
  const value = snapshot.measurements.find((measurement) => measurement.name === name)?.value;
  return typeof value === 'number' ? value : null;
}

/** The signal figures of the monitor, read again while the device is open; `null` values when no pipeline publishes them. */
function usePipelineSignal(services: SdrBlockServices, open: boolean): PipelineSignal {
  const { getMonitorSnapshot } = services.api;
  const [signal, setSignal] = useState<PipelineSignal>({ levelDbfs: null, merDb: null });
  useEffect(() => {
    if (!open || getMonitorSnapshot === undefined) return undefined;
    const controller = new AbortController();
    const read = () => {
      getMonitorSnapshot({ signal: controller.signal }).then(
        (snapshot) => {
          if (controller.signal.aborted) return;
          setSignal({
            levelDbfs: numberOf(snapshot, 'pipeline.signal_level_dbfs'),
            merDb: numberOf(snapshot, 'pipeline.mer_db'),
          });
        },
        () => undefined,
      );
    };
    read();
    const timer = setInterval(read, QUALITY_POLL_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [getMonitorSnapshot, open]);
  return signal;
}

function isOpen(device: SdrDevice): boolean {
  const { lifecycle } = device.availability;
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

/** The quality of the selected band, read again while the device is open; `null` while nothing was measured. */
function useSignalQuality(services: SdrBlockServices, device: string, open: boolean): SignalQualityInfo | null {
  const { api } = services;
  const [info, setInfo] = useState<{ readonly device: string; readonly value: SignalQualityInfo } | null>(null);
  useEffect(() => {
    if (!open) return undefined;
    const controller = new AbortController();
    const read = () => {
      api.getSignalQuality(device, { signal: controller.signal }).then(
        (value) => {
          if (!controller.signal.aborted) setInfo({ device, value });
        },
        () => undefined,
      );
    };
    read();
    const timer = setInterval(read, QUALITY_POLL_MS);
    return () => {
      controller.abort();
      clearInterval(timer);
    };
  }, [api, device, open]);
  return open && info?.device === device ? info.value : null;
}

/**
 * SDR information: the device the station is receiving with (the first open one, else the first
 * listed), its settings from the status resource and the `sdr.status` channel, and the signal quality
 * the spectrum band measurement calculates. A value no source provides is "—" or `Unsupported`, never
 * zero; the RSSI has no source yet and says so.
 */
export function SdrBlock({ services }: { readonly services: SdrBlockServices }) {
  const { t } = useI18n();
  const devices = useSdrDevices(services);
  const [selected, setSelected] = useState<string | null>(null);

  if (devices.status === 'loading') return <LoadingIndicator />;
  if (devices.status === 'error') return <ErrorBlock error={devices.error} onRetry={devices.reload} />;

  const manager = <Link to="/sdr-manager">{t('dashboard.sdrManager')}</Link>;
  const list = devices.list.devices;
  const device = list.find((candidate) => candidate.id === selected) ?? list.find(isOpen) ?? list[0];
  if (device === undefined) {
    return (
      <p>
        {t('dashboard.sdrNone')} {manager}
      </p>
    );
  }
  return (
    <div className="processing">
      {list.length > 1 && (
        <label>
          {t('dashboard.sdrChoose')}{' '}
          <select
            value={device.id}
            onChange={(event) => {
              setSelected(event.target.value);
            }}
          >
            {list.map((candidate) => (
              <option key={candidate.id} value={candidate.id}>
                {deviceTitle(candidate, t('sdr.card.unknownModel'))}
              </option>
            ))}
          </select>
        </label>
      )}
      <DeviceTiles services={services} device={device} />
      <p>{manager}</p>
    </div>
  );
}

function DeviceTiles({ services, device }: { readonly services: SdrBlockServices; readonly device: SdrDevice }) {
  const { t, formatNumber } = useI18n();
  const open = isOpen(device);
  const status = useDeviceStatus(services, device.id, device.availability.lifecycle);
  const quality = useSignalQuality(services, device.id, open);
  const measurement = quality?.measurement ?? null;
  const pipeline = usePipelineSignal(services, open);
  const snrDb = measurement?.snrDb ?? pipeline.merDb;
  const hz = (value: number) => t('sdr.units.hz', { value: formatNumber(value) });

  return (
    <>
      <StatGrid>
        <StatTile label={t('dashboard.sdrDevice')} tone="info">
          {deviceTitle(device, t('sdr.card.unknownModel'))} <RemoteBadge device={device} />
        </StatTile>
        <StatTile label={t('dashboard.sdrManufacturer')} tone="info">
          <Value value={device.manufacturer === '' ? null : device.manufacturer} />
        </StatTile>
        <StatTile label={t('dashboard.sdrState')} tone="info">
          <DeviceStateBadge device={device} />
          <RemoteFacts device={device} status={status.status === 'ready' ? status.value : null} />
        </StatTile>
        {device.remote != null && open && status.status === 'ready' && (
          <StatTile label={t('sdr.remote.throughput')} tone="info">
            <ReceivedRate status={status.value} />
          </StatTile>
        )}
        {status.status === 'ready' && status.value.readOnly === true && (
          <StatTile label={t('sdr.remote.readOnlyBadge')} tone="attention">
            <span title={t('sdr.remote.readOnlyText')}>{t('sdr.remote.readOnlyTitle')}</span>
          </StatTile>
        )}
        {status.status === 'loading' && (
          <StatTile label={t('dashboard.sdrSettings')} tone="info">
            <LoadingIndicator />
          </StatTile>
        )}
        {status.status === 'error' && (
          <StatTile label={t('dashboard.sdrSettings')} tone="error">
            <ErrorBlock error={status.error} onRetry={status.reload} />
          </StatTile>
        )}
        {status.status === 'ready' && <StatusTiles status={status.value} open={open} hz={hz} />}
      </StatGrid>
      {open && (
        <div className="dashboard-meters">
          <StatGrid>
            <StatTile label={t('dashboard.sdrRssi')} tone="info">
              {pipeline.levelDbfs === null ? (
                <Badge dot={false}>{t('states.notImplemented')}</Badge>
              ) : (
                <span title={t('dashboard.sdrLevelEstimated')}>
                  {t('dashboard.sdrLevelValue', { value: formatNumber(pipeline.levelDbfs) })}
                </span>
              )}
            </StatTile>
            <StatTile label={t('dashboard.sdrQuality')} tone="info">
              {measurement === null ? (
                <Value value={null} />
              ) : (
                <span title={t('dashboard.sdrCalculated')}>{t(`spectrum.quality.levels.${measurement.level}`)}</span>
              )}
            </StatTile>
          </StatGrid>
          <Meter
            label={t('dashboard.sdrSnr')}
            value={snrDb}
            min={0}
            max={40}
            unit="dB"
            estimated
            detail={
              measurement !== null
                ? t('dashboard.sdrCalculated')
                : pipeline.merDb !== null
                  ? t('dashboard.sdrCalculatedMer')
                  : t('dashboard.sdrNoBand')
            }
          />
        </div>
      )}
    </>
  );
}

function gainText(gain: SdrAppliedGain, db: (value: number) => string): string {
  if ('overallDb' in gain) return db(gain.overallDb);
  if ('preset' in gain) return `${gain.preset} ${String(gain.index)}`;
  return gain.stages.map((stage) => `${stage.stage} ${stage.db === null ? String(stage.index ?? '—') : db(stage.db)}`).join(', ');
}

function StatusTiles({
  status,
  open,
  hz,
}: {
  readonly status: SdrDeviceStatus;
  readonly open: boolean;
  readonly hz: (value: number) => string;
}) {
  const { t, formatNumber } = useI18n();
  const settings = open ? status.settings : null;
  const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });
  const bias = status.biasTee;
  const loss = status.sampleLoss;
  const agc = settings?.agc;
  return (
    <>
      <StatTile label={t('dashboard.sdrFrequency')} tone="info">
        <Value value={settings === null ? null : hz(settings.frequencyHz)} />
      </StatTile>
      <StatTile label={t('dashboard.sdrSampleRate')} tone="info">
        <Value value={settings === null ? null : t('sdr.units.sps', { value: formatNumber(settings.sampleRateSps) })} />
      </StatTile>
      <StatTile label={t('dashboard.sdrGain')} tone="info">
        <Value value={settings?.gain === undefined ? null : gainText(settings.gain, db)} />
      </StatTile>
      <StatTile label={t('dashboard.sdrAgc')} tone="info">
        <Value value={agc === undefined ? null : (agc.mode ?? t('dashboard.sdrOff'))} />
      </StatTile>
      <StatTile label={t('sdr.form.biasTee')} tone="info">
        {bias === undefined || !open || bias.enabled === null ? (
          bias?.support === 'unsupported' ? (
            <Badge dot={false}>{t('states.unsupported')}</Badge>
          ) : (
            <Value value={null} />
          )
        ) : (
          <span title={bias.provenance === 'commanded' ? t('dashboard.sdrCommanded') : undefined}>
            {bias.enabled ? t('dashboard.sdrOn') : t('dashboard.sdrOff')}
          </span>
        )}
      </StatTile>
      <StatTile label={t('dashboard.sdrSampleLoss')} tone="info">
        {!open ? (
          <Value value={null} />
        ) : loss === null || loss === undefined ? (
          <Badge dot={false}>{t('states.unsupported')}</Badge>
        ) : (
          <ul className="sdr-facts">
            {loss.map((entry) => (
              <li key={entry.origin}>
                {entry.origin === 'notObservable'
                  ? t('sdrManager.status.loss.notObservable')
                  : t('sdrManager.status.lossCount', {
                      origin: t(`sdrManager.status.loss.${entry.origin}`),
                      events: formatNumber(entry.events),
                      samples: formatNumber(entry.samples),
                    })}
              </li>
            ))}
          </ul>
        )}
      </StatTile>
    </>
  );
}
