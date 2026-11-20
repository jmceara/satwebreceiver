// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import { presentApiError } from '../../api/present';
import type { SdrDevice, SdrDeviceStatus } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FrequencyInput } from '../../components/FrequencyInput';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { acceptsFrequency, firstConfiguration, nearestValue } from './firstConfig';
import type { SpectrumServices } from './services';
import { useCommand } from './useCommand';

/** Center frequency offered first: the middle of the 137 MHz weather-satellite band. */
const FIRST_FREQUENCY_HZ = 137_500_000;

/** The device is not open: the one action that gets it going. */
export function ConnectCard({
  services,
  device,
}: {
  readonly services: SpectrumServices;
  readonly device: SdrDevice;
}) {
  const i18n = useI18n();
  const { t } = i18n;
  const connect = useCommand(() => services.api.connectSdrDevice(device.id));
  const failed = device.availability.state === 'error' ? device.availability.reason : null;
  return (
    <Card>
      <CardHeader title={t('spectrum.connect.title')} />
      <CardBody>
        <p>{t('spectrum.connect.text')}</p>
        {failed !== null && (
          <Alert tone="attention" title={t('spectrum.connect.failedTitle')}>
            {failed.message}
          </Alert>
        )}
        {connect.error !== null && (
          <Alert tone="error" title={t('spectrum.connect.refusedTitle')}>
            {presentApiError(connect.error, i18n).message}
          </Alert>
        )}
        <Can permission="sdr.control">
        <div className="spectrum-actions">
          <Button
            variant="primary"
            disabled={connect.pending}
            onClick={() => {
              void connect.run();
            }}
          >
            {connect.pending ? t('spectrum.connect.connecting') : t('spectrum.connect.button')}
          </Button>
        </div>
        </Can>
      </CardBody>
    </Card>
  );
}

/**
 * A device that is open but was never configured needs a first configuration (the frequency, the
 * sample rate and the gain together) before it can stream. The frequency is the operator's; the
 * sample rate and the gain are the nearest the device supports to a modest starting point, and the
 * gain controls of task 054 change them afterwards.
 */
export function FirstConfigCard({
  services,
  device,
  onConfigured,
}: {
  readonly services: SpectrumServices;
  readonly device: SdrDevice;
  readonly onConfigured: (status: SdrDeviceStatus) => void;
}) {
  const i18n = useI18n();
  const { t } = i18n;
  const { api } = services;
  const load = useCallback((signal: AbortSignal) => api.getSdrCapabilities(device.id, { signal }), [api, device.id]);
  const capabilities = useRequest(load);
  const [frequency, setFrequency] = useState<number | null>(FIRST_FREQUENCY_HZ);
  const configure = useCommand((request: NonNullable<ReturnType<typeof firstConfiguration>>) =>
    services.api.changeSdrSettings(device.id, request),
  );

  if (capabilities.status === 'error') return <ErrorBlock error={capabilities.error} onRetry={capabilities.reload} />;
  const known = capabilities.data?.capabilities ?? null;
  if (capabilities.status === 'loading' && known === null) return <LoadingIndicator />;
  if (known === null) {
    return (
      <Alert tone="attention" title={t('spectrum.first.unknownTitle')}>
        {t('spectrum.first.unknown')}
      </Alert>
    );
  }
  const accepted = frequency !== null && acceptsFrequency(known.frequencies, frequency);
  const rate = nearestValue(known.sampleRates, 2_400_000);
  const request = frequency === null || !accepted ? null : firstConfiguration(known, frequency);
  return (
    <Card>
      <CardHeader title={t('spectrum.first.title')} />
      <CardBody>
        <p>{t('spectrum.first.text')}</p>
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (request !== null) {
              void configure.run(request).then((status) => {
                if (status !== null) onConfigured(status);
              });
            }
          }}
        >
          <div className="spectrum-tune">
            <Field
              label={t('spectrum.controls.center')}
              error={frequency !== null && !accepted ? t('spectrum.controls.outOfRange') : undefined}
            >
              {(control) => (
                <FrequencyInput
                  {...control}
                  value={frequency}
                  onChange={setFrequency}
                  unitLabel={t('spectrum.controls.unit')}
                  decimalSeparator={i18n.language === 'pt-BR' ? ',' : '.'}
                />
              )}
            </Field>
            <Button type="submit" variant="primary" disabled={request === null || configure.pending}>
              {t('spectrum.first.button')}
            </Button>
          </div>
        </form>
        {rate !== null && (
          <p className="spectrum-note">{t('spectrum.first.rate', { rate: i18n.formatNumber(rate / 1e6, { maximumFractionDigits: 3 }) })}</p>
        )}
        {configure.error !== null && (
          <Alert tone="error" title={t('spectrum.first.refusedTitle')}>
            {presentApiError(configure.error, i18n).message}
          </Alert>
        )}
      </CardBody>
    </Card>
  );
}
