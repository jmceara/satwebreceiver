// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { presentApiError } from '../../api/present';
import type { SdrCapabilities, SdrDevice, SdrDeviceStatus } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Field } from '../../components/Field';
import { FrequencyInput } from '../../components/FrequencyInput';
import { Modal } from '../../components/Modal';
import { useI18n } from '../../i18n/useI18n';
import { acceptsFrequency } from './firstConfig';
import { GainCard } from './GainCard';
import type { SpectrumServices } from './services';
import type { Command } from './useCommand';

interface ReceiverDialogProps {
  readonly open: boolean;
  readonly onClose: () => void;
  readonly services: SpectrumServices;
  readonly device: SdrDevice;
  readonly status: SdrDeviceStatus;
  readonly onStatus: (status: SdrDeviceStatus) => void;
  readonly capabilities: SdrCapabilities | null;
  readonly nearFullScale: boolean;
  readonly tune: Command<[number], SdrDeviceStatus>;
}

/**
 * The receiver options: its center frequency and its gain. While a reception uses the receiver the frequency is the
 * reception's and is only shown; the gain follows what the device lets change while it receives.
 */
export function ReceiverDialog({ open, onClose, services, device, status, onStatus, capabilities, nearFullScale, tune }: ReceiverDialogProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const settings = status.settings;
  const owner = device.availability.owner;
  const [frequency, setFrequency] = useState<number | null>(settings?.frequencyHz ?? null);
  const [seen, setSeen] = useState(settings?.frequencyHz ?? null);
  if ((settings?.frequencyHz ?? null) !== seen) {
    // The device was retuned (by a drag, a reception or another client): the field follows it.
    setSeen(settings?.frequencyHz ?? null);
    setFrequency(settings?.frequencyHz ?? null);
  }
  const accepted = frequency !== null && (capabilities === null || acceptsFrequency(capabilities.frequencies, frequency));

  return (
    <Modal open={open} title={t('spectrum.receiver.title')} closeLabel={t('spectrum.display.close')} onClose={onClose} size="large">
      <div className="spectrum-dialog">
        <form
          onSubmit={(event) => {
            event.preventDefault();
            if (frequency !== null && accepted && owner === null) {
              void tune.run(frequency).then((answer) => {
                if (answer !== null) onStatus(answer);
              });
            }
          }}
        >
          <div className="spectrum-tune">
            <Field
              label={t('spectrum.controls.center')}
              help={owner === null ? undefined : t('spectrum.controls.ownedHelp', { pipeline: owner.pipeline })}
              error={frequency !== null && !accepted ? t('spectrum.controls.outOfRange') : undefined}
            >
              {(control) => (
                <FrequencyInput
                  {...control}
                  value={frequency}
                  onChange={setFrequency}
                  disabled={owner !== null}
                  unitLabel={t('spectrum.controls.unit')}
                  decimalSeparator={i18n.language === 'pt-BR' ? ',' : '.'}
                />
              )}
            </Field>
            <Button type="submit" variant="primary" disabled={frequency === null || !accepted || tune.pending || owner !== null}>
              {t('spectrum.controls.tune')}
            </Button>
          </div>
        </form>
        {tune.error !== null && (
          <Alert tone="error" title={t('spectrum.controls.tuneRefused')}>
            {presentApiError(tune.error, i18n).message}
          </Alert>
        )}
        <GainCard
          services={services}
          device={device}
          status={status}
          onStatus={onStatus}
          capabilities={capabilities}
          nearFullScale={nearFullScale}
        />
      </div>
    </Modal>
  );
}
