// SPDX-License-Identifier: GPL-3.0-or-later

import { useState, type ReactNode } from 'react';

import { presentApiError } from '../../api/present';
import type { SdrCapabilities, SdrDevice, SdrDeviceStatus } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { FrequencyInput } from '../../components/FrequencyInput';
import { Switch } from '../../components/Switch';
import { useI18n } from '../../i18n/useI18n';
import {
  AgcControl,
  describeSet,
  GainControls,
  UnsupportedValue,
  ValueSetControl,
} from '../configuration/SdrDeviceForm';
import { setAccepts } from '../configuration/sdrEntry';
import { useCommand } from '../spectrum/useCommand';
import { changesOf, draftOf, type ControlDraft } from './controlDraft';
import type { SdrManagerServices } from './services';

interface ControlsCardProps {
  readonly services: SdrManagerServices;
  readonly device: SdrDevice;
  readonly status: SdrDeviceStatus;
  readonly capabilities: SdrCapabilities;
  /** Takes the status a command answered with, before the channel repeats it. */
  readonly onStatus: (status: SdrDeviceStatus) => void;
}

const noProblem = (): undefined => undefined;

/** Disables the controls it wraps (a setting the unit cannot change while it receives). */
function Freezable({ off, children }: { readonly off: boolean; readonly children: ReactNode }) {
  return (
    <fieldset className="sdrm-inner" disabled={off}>
      {children}
    </fieldset>
  );
}

/**
 * The controls of an open device, generated from what its driver reports it supports: a control the
 * receiver lacks is shown as `Unsupported`, one it cannot change while receiving is disabled with
 * the reason, and the screen holds no device logic: the values go to the SDR Control API, which
 * validates them against the open device and answers with the refusal and its reason.
 */
export function ControlsCard({ services, device, status, capabilities, onStatus }: ControlsCardProps) {
  const i18n = useI18n();
  const { t, formatNumber, language } = i18n;
  const applied = status.settings;
  const owner = device.availability.owner;
  const streaming = device.availability.lifecycle === 'streaming';
  const runtime = capabilities.streamingChanges;

  const [draft, setDraft] = useState<ControlDraft>(() => draftOf(applied, capabilities));
  // The values follow the device when it reports others (another client, a pipeline, the answer of a command).
  const appliedKey = JSON.stringify(applied);
  const [seen, setSeen] = useState(appliedKey);
  if (seen !== appliedKey) {
    setSeen(appliedKey);
    setDraft(draftOf(applied, capabilities));
  }
  const [confirmBias, setConfirmBias] = useState(false);

  const change = useCommand((changes: Parameters<SdrManagerServices['api']['changeSdrSettings']>[1]) =>
    services.api.changeSdrSettings(device.id, changes),
  );
  const bias = useCommand((on: boolean) => services.api.changeSdrSettings(device.id, { biasTee: on }));

  const decimal = language === 'pt-BR' ? ',' : '.';
  const hz = (value: number) => t('sdr.units.hz', { value: formatNumber(value) });
  const rate = (value: number) => t('sdr.units.sps', { value: formatNumber(value) });
  const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });

  // Another client controls a SpyServer: its values are shown and none can be changed from here (ADR-034).
  const readOnly = status.readOnly === true;
  const locked = owner !== null;
  // While a pipeline receives, the station lets only these change (ADR-029, task 262).
  const live: readonly string[] = owner?.liveSettings ?? [];
  const ownerHolds = (setting: 'gain' | 'agc' | 'biasTee') => locked && !live.includes(setting);
  // While receiving, a setting the unit cannot change on the fly is shown, disabled, with the reason.
  const frozen = (allowed: boolean) => streaming && !allowed;
  const request = changesOf(draft, applied, capabilities);
  const pendingChanges = request !== null && Object.keys(request).length > 0;
  // Under a pipeline a change is sent only when every field of it may change now.
  const ownerRefuses = locked && request !== null && Object.keys(request).some((field) => !live.includes(field));
  const frequencyBad = draft.frequencyHz === null || !setAccepts(capabilities.frequencies, draft.frequencyHz);
  const rateBad = draft.sampleRateSps === null || !setAccepts(capabilities.sampleRates, draft.sampleRateSps);
  const first = applied === null;
  const refusal = change.error === null ? null : presentApiError(change.error, i18n);
  const biasRefusal = bias.error === null ? null : presentApiError(bias.error, i18n);

  const patch = (next: Partial<ControlDraft>) => {
    setDraft({ ...draft, ...next });
  };

  return (
    <Card>
      <CardHeader title={t('sdrManager.controls.title')} />
      <CardBody>
        <div className="sdrm-controls">
          <p className="sdrm-note">{first ? t('sdrManager.controls.firstHelp') : t('sdrManager.controls.help')}</p>
          {readOnly && <p className="sdrm-note">{t('sdr.remote.readOnlyControls')}</p>}
          {locked && (
            <Alert tone="attention" title={live.length > 0 ? t('sdrManager.controls.ownedLiveTitle') : t('sdrManager.controls.ownedTitle')}>
              {live.length > 0
                ? t('sdrManager.controls.ownedLiveText', { pipeline: owner.pipeline })
                : t('sdrManager.controls.ownedText', { pipeline: owner.pipeline })}
            </Alert>
          )}
          <form
            onSubmit={(event) => {
              event.preventDefault();
              if (request !== null && pendingChanges) {
                void change.run(request).then((answer) => {
                  if (answer !== null) onStatus(answer);
                });
              }
            }}
          >
            <fieldset className="sdrm-fieldset" aria-label={t('sdrManager.controls.group')} disabled={change.pending || readOnly}>
              <FormGrid>
                <Field
                  label={t('sdr.form.frequency')}
                  help={t('sdr.form.accepted', { values: describeSet(capabilities.frequencies, hz) })}
                  error={frequencyBad ? t('sdrManager.controls.outOfRange') : undefined}
                >
                  {(control) => (
                    <Freezable off={locked || frozen(runtime.frequency)}>
                      <FrequencyInput
                        id={control.id}
                        aria-describedby={control['aria-describedby']}
                        aria-invalid={control['aria-invalid']}
                        value={draft.frequencyHz}
                        unitLabel={t('sdr.form.frequencyUnit')}
                        decimalSeparator={decimal}
                        onChange={(value) => {
                          patch({ frequencyHz: value });
                        }}
                      />
                    </Freezable>
                  )}
                </Field>
                <Field
                  label={t('sdr.form.sampleRate')}
                  help={
                    frozen(runtime.sampleRate)
                      ? t('sdrManager.controls.noRuntime')
                      : t('sdr.form.accepted', { values: describeSet(capabilities.sampleRates, rate) })
                  }
                  error={rateBad ? t('sdrManager.controls.outOfRange') : undefined}
                >
                  {(control) => (
                    <Freezable off={locked || frozen(runtime.sampleRate)}>
                      <ValueSetControl
                        id={control.id}
                        set={capabilities.sampleRates}
                        value={draft.sampleRateSps}
                        show={rate}
                        describedBy={control['aria-describedby']}
                        invalid={control['aria-invalid'] === true}
                        onChange={(value) => {
                          patch({ sampleRateSps: value });
                        }}
                      />
                    </Freezable>
                  )}
                </Field>
                <Field
                  label={t('sdr.form.bandwidth')}
                  help={
                    capabilities.bandwidths === null
                      ? t('sdr.form.bandwidthUnsupported')
                      : frozen(runtime.bandwidth)
                        ? t('sdrManager.controls.noRuntime')
                        : t('sdr.form.accepted', { values: describeSet(capabilities.bandwidths, hz) })
                  }
                >
                  {(control) =>
                    capabilities.bandwidths === null ? (
                      <UnsupportedValue id={control.id} />
                    ) : (
                      <Freezable off={locked || frozen(runtime.bandwidth)}>
                        <ValueSetControl
                          id={control.id}
                          set={capabilities.bandwidths}
                          value={draft.bandwidthHz}
                          show={hz}
                          optional={t('sdr.form.driverChoice')}
                          describedBy={control['aria-describedby']}
                          invalid={control['aria-invalid'] === true}
                          onChange={(value) => {
                            patch({ bandwidthHz: value });
                          }}
                        />
                      </Freezable>
                    )
                  }
                </Field>
                <fieldset className="sdrm-inner" disabled={ownerHolds('gain') || frozen(runtime.gain)}>
                  {draft.gain === null && (
                    <Field label={t('sdr.form.gain')} help={t('sdr.form.gainUnsupported')} wide>
                      {(control) => <UnsupportedValue id={control.id} />}
                    </Field>
                  )}
                  {draft.gain !== null && (
                    <GainControls
                      gain={capabilities.gain}
                      value={draft.gain}
                      problem={noProblem}
                      db={db}
                      onChange={(gain) => {
                        patch({ gain });
                      }}
                    />
                  )}
                  {frozen(runtime.gain) && <p className="sdrm-note">{t('sdrManager.controls.noRuntime')}</p>}
                </fieldset>
                <fieldset className="sdrm-inner" disabled={ownerHolds('agc') || frozen(runtime.agc)}>
                  <AgcControl
                    modes={capabilities.agcModes}
                    value={draft.agc}
                    error={undefined}
                    onChange={(mode) => {
                      patch({ agc: mode });
                    }}
                  />
                  {frozen(runtime.agc) && capabilities.agcModes.length > 0 && (
                    <p className="sdrm-note">{t('sdrManager.controls.noRuntime')}</p>
                  )}
                </fieldset>
              </FormGrid>
              <div className="sdrm-actions">
                <Button
                  type="submit"
                  variant="primary"
                  disabled={ownerRefuses || change.pending || !pendingChanges || frequencyBad || rateBad}
                >
                  {change.pending ? t('sdrManager.controls.applying') : first ? t('sdrManager.controls.applyFirst') : t('sdrManager.controls.apply')}
                </Button>
                <Button
                  disabled={change.pending || readOnly}
                  onClick={() => {
                    setDraft(draftOf(applied, capabilities));
                  }}
                >
                  {t('sdrManager.controls.reset')}
                </Button>
              </div>
            </fieldset>
          </form>
          {refusal !== null && (
            <Alert tone="error" title={t('sdrManager.controls.refusedTitle')}>
              <p>{refusal.message}</p>
              {Object.entries(refusal.fields).length > 0 && (
                <ul>
                  {Object.entries(refusal.fields).map(([field, text]) => (
                    <li key={field}>
                      <code>{field}</code>: {text}
                    </li>
                  ))}
                </ul>
              )}
            </Alert>
          )}

          <section className="sdrm-bias" aria-labelledby="sdrm-bias-title">
            <h3 id="sdrm-bias-title" className="sdr-heading">
              {t('sdr.form.biasTee')}
            </h3>
            {!capabilities.biasTee.supported ? (
              <>
                <UnsupportedValue id="sdrm-bias-unsupported" />
                <p className="sdrm-note">{t('sdr.form.biasUnsupported')}</p>
              </>
            ) : (
              <>
                <Switch
                  label={t('sdr.form.biasSwitch')}
                  help={t('sdrManager.bias.help')}
                  checked={status.biasTee?.enabled === true}
                  disabled={readOnly || ownerHolds('biasTee') || bias.pending || frozen(runtime.biasTee)}
                  onChange={(event) => {
                    if (event.target.checked) {
                      setConfirmBias(true);
                    } else {
                      void bias.run(false).then((answer) => {
                        if (answer !== null) onStatus(answer);
                      });
                    }
                  }}
                />
                <p className="sdrm-note">
                  {status.biasTee?.provenance === 'read_back'
                    ? t('sdr.form.biasReadback')
                    : t('sdr.form.biasCommanded')}
                </p>
                {frozen(runtime.biasTee) && <p className="sdrm-note">{t('sdrManager.controls.noRuntime')}</p>}
                {capabilities.biasTee.limitations.length > 0 && (
                  <ul className="sdr-facts">
                    {capabilities.biasTee.limitations.map((limit) => (
                      <li key={limit} lang="en">
                        {limit}
                      </li>
                    ))}
                  </ul>
                )}
              </>
            )}
            {biasRefusal !== null && (
              <Alert tone="error" title={t('sdrManager.bias.refusedTitle')}>
                {biasRefusal.message}
              </Alert>
            )}
          </section>
        </div>
        <ConfirmDialog
          open={confirmBias}
          tone="danger"
          title={t('sdr.form.biasConfirmTitle')}
          message={
            <>
              <p>{t('sdr.form.biasConfirmText')}</p>
              <p>{t('sdr.form.biasConfirmCheck')}</p>
            </>
          }
          confirmLabel={t('sdr.form.biasConfirmYes')}
          cancelLabel={t('common.cancel')}
          closeLabel={t('common.close')}
          onCancel={() => {
            setConfirmBias(false);
          }}
          onConfirm={() => {
            setConfirmBias(false);
            void bias.run(true).then((answer) => {
              if (answer !== null) onStatus(answer);
            });
          }}
        />
      </CardBody>
    </Card>
  );
}
