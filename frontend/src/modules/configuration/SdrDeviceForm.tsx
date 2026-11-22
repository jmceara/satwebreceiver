// SPDX-License-Identifier: GPL-3.0-or-later

import { useState, type ReactNode } from 'react';

import type {
  SdrCapabilities,
  SdrCapabilitiesAnswer,
  SdrGainModel,
  SdrGainStage,
  SdrValueSet,
} from '../../api/types';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { FrequencyInput } from '../../components/FrequencyInput';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { suggestedRate, type ReceiverNeeds } from './receiverAdvice';
import {
  defaultGain,
  defaultReceiver,
  gainModes,
  nearestInSet,
  setAccepts,
  setMaximum,
  setMinimum,
  setStep,
  settingValue,
  type DeviceSettingValue,
  type EntryDraft,
  type GainDraft,
  type GainMode,
  type ReceiverDraft,
  type StageDraft,
} from './sdrEntry';

/** What the form knows of the capabilities of the device it edits. */
export type CapabilitiesView =
  | { readonly status: 'loading' }
  | { readonly status: 'error'; readonly error: unknown }
  | { readonly status: 'ready'; readonly answer: SdrCapabilitiesAnswer };

interface SdrDeviceFormProps {
  readonly entry: EntryDraft;
  readonly onChange: (entry: EntryDraft) => void;
  readonly capabilities: CapabilitiesView;
  /** Reads the capabilities by opening a free device briefly; `null` when the device cannot be probed. */
  readonly onProbe: (() => void) | null;
  readonly probing: boolean;
  readonly onRetry: () => void;
  /** The problem the server reported for a control, by its path inside the entry (`settings.gain`). */
  readonly problem: (path: string) => string | undefined;
  /**
   * Why the receiver offers one sample format only, shown under it (a remote receiver streams the
   * format of its connection); a format the driver fixes is a fact, never a selector (ADR-035).
   */
  readonly formatNote?: string | undefined;
  /** Shown under the receiver settings: the estimated network use of a remote receiver (task 295). */
  readonly receiverFooter?: ReactNode | undefined;
  /**
   * What the receptions that use this receiver need (task 296); `null` while it is read. Absent: the
   * form shows no recommendation (outside Configuration → SDR).
   */
  readonly needs?: ReceiverNeeds | null | undefined;
}

const MIN_INTERVAL_MS = 100;
const MAX_INTERVAL_MS = 600_000;

/** A decimal number from text: `.` and `,` both separate the decimals; `null` when it is not one. */
function parseNumber(text: string): number | null {
  const trimmed = text.trim().replace(',', '.');
  if (!/^-?\d+(\.\d+)?$/.test(trimmed)) return null;
  const value = Number(trimmed);
  return Number.isFinite(value) ? value : null;
}

interface NumberBoxProps {
  readonly id: string;
  readonly label?: string | undefined;
  readonly value: number | null;
  readonly accepts: (value: number) => boolean;
  readonly onChange: (value: number | null) => void;
  readonly describedBy?: string | undefined;
  readonly invalid?: boolean | undefined;
  readonly disabled?: boolean | undefined;
}

/**
 * A number typed as text. A value the receiver does not accept is not given to the form: the
 * entry holds `null` for it, and saving is refused until it is fixed.
 */
function NumberBox({ id, label, value, accepts, onChange, describedBy, invalid, disabled }: NumberBoxProps) {
  const [text, setText] = useState(value === null ? '' : String(value));
  const [shown, setShown] = useState(value);
  if (value !== shown) {
    setShown(value);
    if (value !== parseNumber(text)) setText(value === null ? '' : String(value));
  }
  return (
    <Input
      id={id}
      type="text"
      inputMode="decimal"
      aria-label={label}
      aria-describedby={describedBy}
      aria-invalid={invalid === true ? true : undefined}
      disabled={disabled}
      value={text}
      onChange={(event) => {
        setText(event.target.value);
        const parsed = parseNumber(event.target.value);
        onChange(parsed !== null && accepts(parsed) ? parsed : null);
      }}
    />
  );
}

/** The accepted values of a set as text, with a unit: a list, or its ranges with their steps. */
export function describeSet(set: SdrValueSet, show: (value: number) => string): string {
  if (set.kind === 'list') return set.values.map(show).join(', ');
  return set.ranges
    .map((range) => {
      const span = `${show(range.min)}–${show(range.max)}`;
      return range.step === null ? span : `${span} / ${show(range.step)}`;
    })
    .join('; ');
}

/** The form of one device, generated from its capabilities and the entry being edited. */
export function SdrDeviceForm({ entry, onChange, capabilities, onProbe, probing, onRetry, problem, formatNote, receiverFooter, needs }: SdrDeviceFormProps) {
  const { t, formatNumber, language } = useI18n();
  const [confirmBias, setConfirmBias] = useState(false);
  const caps = capabilities.status === 'ready' ? capabilities.answer.capabilities : null;
  const change = (patch: Partial<EntryDraft>) => {
    onChange({ ...entry, ...patch });
  };
  const receiver = entry.settings;
  const changeReceiver = (patch: Partial<ReceiverDraft>) => {
    if (receiver !== null) change({ settings: { ...receiver, ...patch } });
  };
  const decimal = language === 'pt-BR' ? ',' : '.';
  const hz = (value: number) => t('sdr.units.hz', { value: formatNumber(value) });
  const rate = (value: number) => t('sdr.units.sps', { value: formatNumber(value) });
  const db = (value: number) => t('sdr.units.db', { value: formatNumber(value) });
  const megaRate = (value: number) => t('sdr.advice.msps', { value: formatNumber(value / 1e6, { maximumFractionDigits: 3 }) });
  const megaHz = (value: number) => t('sdr.advice.mhz', { value: formatNumber(value / 1e6, { maximumFractionDigits: 3 }) });
  const suggested = caps === null || needs == null ? null : suggestedRate(caps.sampleRates, needs.minSampleRate);
  const belowNeed =
    receiver !== null && receiver.sampleRate !== null && needs?.minSampleRate != null && receiver.sampleRate < needs.minSampleRate;

  return (
    <div className="sdr-form">
      <CapabilitiesNotice capabilities={capabilities} onProbe={onProbe} probing={probing} onRetry={onRetry} />
      {problem('') !== undefined && (
        <Alert tone="error" title={t('sdr.form.problemTitle')}>
          {problem('')}
        </Alert>
      )}
      <fieldset className="sdr-group">
        <legend>{t('sdr.form.startup')}</legend>
        <FormGrid>
          <div className="field field-full">
            <Switch
              label={t('sdr.form.connectAtStartup')}
              help={t('sdr.form.connectAtStartupHelp')}
              checked={entry.connectAtStartup}
              onChange={(event) => {
                change({ connectAtStartup: event.target.checked });
              }}
            />
          </div>
          <div className="field field-full">
            <Switch
              label={t('sdr.form.recordAtStartup')}
              help={t('sdr.form.recordAtStartupHelp')}
              checked={entry.recordAtStartup}
              onChange={(event) => {
                change({ recordAtStartup: event.target.checked });
              }}
            />
          </div>
        </FormGrid>
      </fieldset>

      <fieldset className="sdr-group">
        <legend>{t('sdr.form.reconnect')}</legend>
        <FormGrid>
          <div className="field field-full">
            <Switch
              label={t('sdr.form.reconnectEnabled')}
              help={t('sdr.form.reconnectEnabledHelp')}
              checked={entry.reconnect.enabled}
              onChange={(event) => {
                change({ reconnect: { ...entry.reconnect, enabled: event.target.checked } });
              }}
            />
          </div>
          {(
            [
              ['initialIntervalMs', 'sdr.form.reconnectInitial'],
              ['maxIntervalMs', 'sdr.form.reconnectMax'],
            ] as const
          ).map(([key, label]) => (
            <Field
              key={key}
              label={t(label)}
              help={t('sdr.form.milliseconds', { minimum: MIN_INTERVAL_MS, maximum: MAX_INTERVAL_MS })}
              error={
                problem(`reconnect.${key}`) ??
                (entry.reconnect[key] === null ? t('sdr.form.wholeNumber', { minimum: MIN_INTERVAL_MS, maximum: MAX_INTERVAL_MS }) : undefined)
              }
            >
              {(control) => (
                <NumberBox
                  id={control.id}
                  value={entry.reconnect[key]}
                  accepts={(value) => Number.isInteger(value) && value >= MIN_INTERVAL_MS && value <= MAX_INTERVAL_MS}
                  onChange={(value) => {
                    change({ reconnect: { ...entry.reconnect, [key]: value } });
                  }}
                  describedBy={control['aria-describedby']}
                  invalid={control['aria-invalid'] === true}
                  disabled={!entry.reconnect.enabled}
                />
              )}
            </Field>
          ))}
        </FormGrid>
      </fieldset>

      <fieldset className="sdr-group">
        <legend>{t('sdr.form.receiver')}</legend>
        {caps === null ? (
          <p className="sdr-unavailable">{t('sdr.form.receiverNeedsCapabilities')}</p>
        ) : (
          <>
            <div className="field field-full">
              <Switch
                label={t('sdr.form.receiverRemember')}
                help={t('sdr.form.receiverRememberHelp')}
                checked={receiver !== null}
                onChange={(event) => {
                  change({ settings: event.target.checked ? defaultReceiver(caps) : null });
                }}
              />
            </div>
            {receiver !== null && (
              <FormGrid>
                <Field
                  label={t('sdr.form.frequency')}
                  help={`${t('sdr.advice.frequency')} ${t('sdr.form.accepted', { values: describeSet(caps.frequencies, hz) })}`}
                  error={problem('settings.frequencyHz') ?? (receiver.frequencyHz === null ? t('sdr.form.valueRequired') : undefined)}
                >
                  {(control) => (
                    <FrequencyInput
                      id={control.id}
                      aria-describedby={control['aria-describedby']}
                      aria-invalid={control['aria-invalid']}
                      value={receiver.frequencyHz}
                      unitLabel={t('sdr.form.frequencyUnit')}
                      decimalSeparator={decimal}
                      onChange={(value) => {
                        changeReceiver({ frequencyHz: value !== null && setAccepts(caps.frequencies, value) ? value : null });
                      }}
                    />
                  )}
                </Field>
                <Field
                  label={t('sdr.form.sampleRate')}
                  help={`${t('sdr.advice.sampleRate')} ${t('sdr.form.accepted', { values: describeSet(caps.sampleRates, rate) })}`}
                  error={problem('settings.sampleRate') ?? (receiver.sampleRate === null ? t('sdr.form.valueRequired') : undefined)}
                >
                  {(control) => (
                    <ValueSetControl
                      id={control.id}
                      set={caps.sampleRates}
                      value={receiver.sampleRate}
                      show={(value) => (value === suggested ? t('sdr.advice.suggestedOption', { value: rate(value) }) : rate(value))}
                      describedBy={control['aria-describedby']}
                      invalid={control['aria-invalid'] === true}
                      onChange={(value) => {
                        changeReceiver({ sampleRate: value });
                      }}
                    />
                  )}
                </Field>
                {needs !== undefined && (
                  <RateAdvice
                    needs={needs}
                    suggested={suggested}
                    current={receiver.sampleRate}
                    below={belowNeed}
                    show={megaRate}
                    onUse={(value) => {
                      changeReceiver({ sampleRate: value });
                    }}
                  />
                )}
                <Field
                  label={t('sdr.form.bandwidth')}
                  help={[
                    t('sdr.advice.bandwidth'),
                    needs?.minBandwidthHz == null ? null : t('sdr.advice.bandwidthNeed', { value: megaHz(needs.minBandwidthHz) }),
                    caps.bandwidths === null ? t('sdr.form.bandwidthUnsupported') : t('sdr.form.accepted', { values: describeSet(caps.bandwidths, hz) }),
                  ]
                    .filter((part) => part !== null)
                    .join(' ')}
                  error={problem('settings.bandwidthHz')}
                >
                  {(control) =>
                    caps.bandwidths === null ? (
                      <UnsupportedValue id={control.id} />
                    ) : (
                      <ValueSetControl
                        id={control.id}
                        set={caps.bandwidths}
                        value={receiver.bandwidthHz}
                        show={hz}
                        optional={t('sdr.form.driverChoice')}
                        describedBy={control['aria-describedby']}
                        invalid={control['aria-invalid'] === true}
                        onChange={(value) => {
                          changeReceiver({ bandwidthHz: value });
                        }}
                      />
                    )
                  }
                </Field>
                <Field
                  label={t('sdr.form.format')}
                  help={caps.formats.length === 1 ? (formatNote ?? t('sdr.form.formatFixed')) : `${t('sdr.advice.format')} ${t('sdr.form.formatHelp')}`}
                  error={problem('settings.format') ?? (receiver.format === '' ? t('sdr.form.valueRequired') : undefined)}
                >
                  {(control) =>
                    caps.formats.length === 1 && caps.formats[0] !== undefined ? (
                      <p id={control.id} className="sdr-fixed-value">
                        {caps.formats[0].resolutionBits === null
                          ? caps.formats[0].format
                          : t('sdr.form.formatBits', { format: caps.formats[0].format, bits: caps.formats[0].resolutionBits })}
                      </p>
                    ) : (
                    <Select
                      id={control.id}
                      aria-describedby={control['aria-describedby']}
                      value={receiver.format}
                      onChange={(event) => {
                        changeReceiver({ format: event.target.value });
                      }}
                    >
                      {caps.formats.map((format) => (
                        <option key={format.format} value={format.format}>
                          {format.resolutionBits === null
                            ? format.format
                            : t('sdr.form.formatBits', { format: format.format, bits: format.resolutionBits })}
                        </option>
                      ))}
                    </Select>
                    )
                  }
                </Field>
                <p className="field-help field-full">{t('sdr.advice.gain')}</p>
                <GainControls
                  gain={caps.gain}
                  value={receiver.gain}
                  onChange={(gain) => {
                    changeReceiver({ gain });
                  }}
                  problem={problem}
                  db={db}
                />
                <AgcControl
                  modes={caps.agcModes}
                  value={receiver.agc}
                  error={problem('settings.agc')}
                  onChange={(agc) => {
                    changeReceiver({ agc });
                  }}
                />
                {caps.deviceSettings.map((descriptor) => (
                  <DeviceSettingControl
                    key={descriptor.key}
                    descriptor={descriptor}
                    value={settingValue(descriptor, receiver.deviceSettings[descriptor.key])}
                    error={problem(`settings.deviceSettings.${descriptor.key}`)}
                    onChange={(value) => {
                      changeReceiver({ deviceSettings: { ...receiver.deviceSettings, [descriptor.key]: value } });
                    }}
                  />
                ))}
              </FormGrid>
            )}
            {receiverFooter}
          </>
        )}
      </fieldset>

      <fieldset className="sdr-group">
        <legend>{t('sdr.form.biasTee')}</legend>
        <p className="field-help">{t('sdr.advice.biasTee')}</p>
        <BiasTeeControl
          caps={caps}
          capabilitiesReady={capabilities.status === 'ready'}
          on={entry.biasTee}
          error={problem('biasTee')}
          onTurnOn={() => {
            setConfirmBias(true);
          }}
          onTurnOff={() => {
            change({ biasTee: false });
          }}
        />
      </fieldset>
      {receiver !== null && caps !== null && <p className="sdr-note">{t('sdr.form.capabilitiesRevision', { revision: caps.revision })}</p>}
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
          change({ biasTee: true });
        }}
      />
    </div>
  );
}

/** Where the capabilities come from, and what to do when they are not known. */
function CapabilitiesNotice({
  capabilities,
  onProbe,
  probing,
  onRetry,
}: Pick<SdrDeviceFormProps, 'capabilities' | 'onProbe' | 'probing' | 'onRetry'>) {
  const { t, formatDateTime } = useI18n();
  if (capabilities.status === 'loading' || probing) {
    return (
      <div role="status">
        <p className="sdr-note">{probing ? t('sdr.form.probing') : t('sdr.form.loadingCapabilities')}</p>
        <LoadingIndicator />
      </div>
    );
  }
  if (capabilities.status === 'error') {
    return (
      <Alert tone="error" title={t('sdr.form.capabilitiesFailedTitle')}>
        <p>{t('sdr.form.capabilitiesFailed')}</p>
        <Button onClick={onRetry}>{t('sdr.form.retry')}</Button>
      </Alert>
    );
  }
  const { answer } = capabilities;
  const observed = answer.observedAt === null ? null : new Date(answer.observedAt);
  switch (answer.source) {
    case 'live':
    case 'probed':
      return null;
    case 'lastKnown':
      return (
        <Alert tone="attention" title={t('sdr.form.lastKnownTitle')}>
          {t('sdr.form.lastKnown', {
            time: observed === null || Number.isNaN(observed.getTime()) ? '—' : formatDateTime(observed, 'utc'),
          })}
        </Alert>
      );
    case 'unknown':
      return (
        <Alert tone="attention" title={t('sdr.form.unknownTitle')}>
          <p>{onProbe === null ? t('sdr.form.unknownCannotProbe') : t('sdr.form.unknownProbe')}</p>
          {onProbe !== null && <Button onClick={onProbe}>{t('sdr.form.probe')}</Button>}
        </Alert>
      );
  }
}

/** A setting the receiver does not have: shown as such, never hidden and never simulated. */
export function UnsupportedValue({ id }: { readonly id: string }) {
  const { t } = useI18n();
  return (
    <span id={id} className="sdr-unsupported">
      <Badge dot={false}>{t('states.unsupported')}</Badge>
    </span>
  );
}

interface ValueSetControlProps {
  readonly id: string;
  readonly set: SdrValueSet;
  readonly value: number | null;
  readonly show: (value: number) => string;
  /** Text of the choice that leaves the value to the driver; the control then accepts `null`. */
  readonly optional?: string | undefined;
  readonly describedBy?: string | undefined;
  readonly invalid?: boolean | undefined;
  readonly onChange: (value: number | null) => void;
}

/** A discrete list is a select; ranges are a number (the accepted values are in the help). */
export function ValueSetControl({ id, set, value, show, optional, describedBy, invalid, onChange }: ValueSetControlProps) {
  const { t } = useI18n();
  if (set.kind === 'list') {
    return (
      <Select
        id={id}
        aria-describedby={describedBy}
        aria-invalid={invalid === true ? true : undefined}
        value={value === null ? '' : String(value)}
        onChange={(event) => {
          onChange(event.target.value === '' ? null : Number(event.target.value));
        }}
      >
        <option value="">{optional ?? t('sdr.form.choose')}</option>
        {set.values.map((entry) => (
          <option key={entry} value={String(entry)}>
            {show(entry)}
          </option>
        ))}
      </Select>
    );
  }
  return (
    <NumberBox
      id={id}
      value={value}
      accepts={(entry) => setAccepts(set, entry)}
      onChange={onChange}
      describedBy={describedBy}
      invalid={invalid}
    />
  );
}

/** A number with a slider when the values are one stepped range, and the unit, range and step in the help. */
function LevelControl({
  id,
  label,
  set,
  value,
  onChange,
  show,
  describedBy,
  invalid,
}: {
  readonly id: string;
  readonly label: string;
  readonly set: SdrValueSet;
  readonly value: number | null;
  readonly onChange: (value: number | null) => void;
  readonly show: (value: number) => string;
  readonly describedBy?: string | undefined;
  readonly invalid?: boolean | undefined;
}) {
  const minimum = setMinimum(set);
  const maximum = setMaximum(set);
  const step = setStep(set);
  if (set.kind === 'list' || minimum === null || maximum === null || step === null) {
    return (
      <ValueSetControl id={id} set={set} value={value} show={show} describedBy={describedBy} invalid={invalid} onChange={onChange} />
    );
  }
  return (
    <div className="sdr-level">
      <input
        type="range"
        className="sdr-slider"
        aria-label={label}
        min={minimum}
        max={maximum}
        step={step}
        value={value ?? minimum}
        onChange={(event) => {
          onChange(nearestInSet(set, Number(event.target.value)));
        }}
      />
      <NumberBox id={id} label={label} value={value} accepts={(entry) => setAccepts(set, entry)} onChange={onChange} describedBy={describedBy} invalid={invalid} />
    </div>
  );
}

interface GainControlsProps {
  readonly gain: SdrGainModel;
  readonly value: GainDraft;
  readonly onChange: (gain: GainDraft) => void;
  readonly problem: (path: string) => string | undefined;
  readonly db: (value: number) => string;
}

/** The gain controls of a device, generated from its gain model; shared with the Spectrum Analyzer. */
export function GainControls({ gain, value, onChange, problem, db }: GainControlsProps) {
  const { t, formatNumber } = useI18n();
  const modes = gainModes(gain);
  if (modes.length === 0) {
    return (
      <Field label={t('sdr.form.gain')} help={t('sdr.form.gainUnsupported')} wide>
        {(control) => <UnsupportedValue id={control.id} />}
      </Field>
    );
  }
  const mode: GainMode = modes.includes(value.mode) ? value.mode : (modes[0] ?? 'overall');
  const gainError = problem('settings.gain') ?? problem('settings.gain.mode');
  return (
    <>
      {modes.length > 1 && (
        <Field label={t('sdr.form.gainMode')} help={t('sdr.form.gainModeHelp')} error={gainError} wide>
          {(control) => (
            <Select
              id={control.id}
              aria-describedby={control['aria-describedby']}
              value={mode}
              onChange={(event) => {
                onChange(defaultGain(gain, event.target.value as GainMode));
              }}
            >
              {modes.map((entry) => (
                <option key={entry} value={entry}>
                  {t(`sdr.form.gainModes.${entry}` as TranslationKey)}
                </option>
              ))}
            </Select>
          )}
        </Field>
      )}
      {mode === 'overall' && gain.overall !== null && value.mode === 'overall' && (
        <Field
          label={t('sdr.form.gainOverall')}
          help={t('sdr.form.accepted', { values: describeSet(gain.overall, db) })}
          error={gainError ?? problem('settings.gain.db') ?? (value.db === null ? t('sdr.form.valueRequired') : undefined)}
        >
          {(control) =>
            gain.overall === null ? null : (
              <LevelControl
                id={control.id}
                label={t('sdr.form.gainOverall')}
                set={gain.overall}
                value={value.db}
                show={db}
                describedBy={control['aria-describedby']}
                invalid={control['aria-invalid'] === true}
                onChange={(next) => {
                  onChange({ mode: 'overall', db: next });
                }}
              />
            )
          }
        </Field>
      )}
      {mode === 'stages' &&
        value.mode === 'stages' &&
        gain.stages.map((stage, position) => (
          <StageControl
            key={stage.name}
            stage={stage}
            draft={value.stages.find((entry) => entry.stage === stage.name) ?? null}
            error={problem(`settings.gain.stages[${String(position)}]`)}
            db={db}
            onChange={(next) => {
              const others = value.stages.filter((entry) => entry.stage !== stage.name);
              const ordered = gain.stages.flatMap((known) =>
                known.name === stage.name ? [next] : others.filter((entry) => entry.stage === known.name),
              );
              onChange({ mode: 'stages', stages: ordered });
            }}
          />
        ))}
      {mode === 'preset' && value.mode === 'preset' && (
        <>
          <Field label={t('sdr.form.gainPreset')} error={gainError}>
            {(control) => (
              <Select
                id={control.id}
                aria-describedby={control['aria-describedby']}
                value={value.name}
                onChange={(event) => {
                  onChange({ mode: 'preset', name: event.target.value, index: 0 });
                }}
              >
                {gain.presets.map((preset) => (
                  <option key={preset.name} value={preset.name}>
                    {preset.name}
                  </option>
                ))}
              </Select>
            )}
          </Field>
          {(() => {
            const preset = gain.presets.find((entry) => entry.name === value.name);
            const maximum = preset?.maxIndex ?? 0;
            return (
              <Field
                label={t('sdr.form.gainPresetIndex')}
                help={t('sdr.form.indexRange', { maximum: formatNumber(maximum) })}
                error={problem('settings.gain.index') ?? (value.index === null ? t('sdr.form.valueRequired') : undefined)}
              >
                {(control) => (
                  <LevelControl
                    id={control.id}
                    label={t('sdr.form.gainPresetIndex')}
                    set={{ kind: 'ranges', ranges: [{ min: 0, max: maximum, step: 1 }] }}
                    value={value.index}
                    show={(entry) => formatNumber(entry)}
                    describedBy={control['aria-describedby']}
                    invalid={control['aria-invalid'] === true}
                    onChange={(index) => {
                      onChange({ mode: 'preset', name: value.name, index });
                    }}
                  />
                )}
              </Field>
            );
          })()}
        </>
      )}
    </>
  );
}

function StageControl({
  stage,
  draft,
  error,
  db,
  onChange,
}: {
  readonly stage: SdrGainStage;
  readonly draft: StageDraft | null;
  readonly error: string | undefined;
  readonly db: (value: number) => string;
  readonly onChange: (stage: StageDraft) => void;
}) {
  const { t, formatNumber } = useI18n();
  const decibels = stage.scale.kind === 'decibels';
  const set: SdrValueSet =
    stage.scale.kind === 'decibels'
      ? stage.scale.values
      : { kind: 'ranges', ranges: [{ min: 0, max: stage.scale.max, step: 1 }] };
  const value = draft === null ? null : draft.value;
  const help = decibels
    ? t('sdr.form.accepted', { values: describeSet(set, db) })
    : t('sdr.form.indexRange', { maximum: formatNumber(stage.scale.kind === 'index' ? stage.scale.max : 0) });
  return (
    <Field
      label={t('sdr.form.gainStage', { stage: stage.name })}
      help={help}
      error={error ?? (value === null ? t('sdr.form.valueRequired') : undefined)}
    >
      {(control) => (
        <LevelControl
          id={control.id}
          label={t('sdr.form.gainStage', { stage: stage.name })}
          set={set}
          value={value}
          show={decibels ? db : (entry) => formatNumber(entry)}
          describedBy={control['aria-describedby']}
          invalid={control['aria-invalid'] === true}
          onChange={(next) => {
            onChange({ stage: stage.name, unit: decibels ? 'db' : 'index', value: next });
          }}
        />
      )}
    </Field>
  );
}

/** The AGC control of a device, generated from its AGC modes; shared with the Spectrum Analyzer. */
export function AgcControl({
  modes,
  value,
  error,
  onChange,
}: {
  readonly modes: readonly string[];
  readonly value: string | null;
  readonly error: string | undefined;
  readonly onChange: (mode: string | null) => void;
}) {
  const { t } = useI18n();
  const [only] = modes;
  if (only === undefined) {
    return (
      <Field label={t('sdr.form.agc')} help={t('sdr.form.agcUnsupported')}>
        {(control) => <UnsupportedValue id={control.id} />}
      </Field>
    );
  }
  if (modes.length === 1) {
    return (
      <div className="field">
        <Switch
          label={t('sdr.form.agc')}
          help={t('sdr.form.agcHelp', { mode: only })}
          checked={value === only}
          onChange={(event) => {
            onChange(event.target.checked ? only : null);
          }}
        />
        {error !== undefined && <p className="field-error">{error}</p>}
      </div>
    );
  }
  return (
    <Field label={t('sdr.form.agc')} help={t('sdr.form.agcModesHelp')} error={error}>
      {(control) => (
        <Select
          id={control.id}
          aria-describedby={control['aria-describedby']}
          value={value ?? ''}
          onChange={(event) => {
            onChange(event.target.value === '' ? null : event.target.value);
          }}
        >
          <option value="">{t('sdr.form.agcOff')}</option>
          {modes.map((mode) => (
            <option key={mode} value={mode}>
              {mode}
            </option>
          ))}
        </Select>
      )}
    </Field>
  );
}

/** One setting particular to the model, from the descriptor the driver sent: its label and its limits come from there. */
function DeviceSettingControl({
  descriptor,
  value,
  error,
  onChange,
}: {
  readonly descriptor: SdrCapabilities['deviceSettings'][number];
  readonly value: DeviceSettingValue | null;
  readonly error: string | undefined;
  readonly onChange: (value: DeviceSettingValue | null) => void;
}) {
  const { t, formatNumber } = useI18n();
  if (descriptor.kind === 'bool') {
    return (
      <div className="field">
        <Switch
          label={descriptor.label}
          checked={value === true}
          onChange={(event) => {
            onChange(event.target.checked);
          }}
        />
        {error !== undefined && <p className="field-error">{error}</p>}
      </div>
    );
  }
  if (descriptor.kind === 'choice') {
    return (
      <Field label={descriptor.label} error={error}>
        {(control) => (
          <Select
            id={control.id}
            aria-describedby={control['aria-describedby']}
            value={value === null ? '' : String(value)}
            onChange={(event) => {
              onChange(event.target.value);
            }}
          >
            {descriptor.choices.map((choice) => (
              <option key={choice} value={choice}>
                {choice}
              </option>
            ))}
          </Select>
        )}
      </Field>
    );
  }
  const { min, max, step } = descriptor;
  const integer = descriptor.kind === 'integer';
  const accepts = (entry: number) =>
    (!integer || Number.isInteger(entry)) &&
    (min === null || entry >= min) &&
    (max === null || entry <= max) &&
    (step === null || step <= 1 || min === null || (entry - min) % step === 0);
  const range =
    min !== null && max !== null ? t('sdr.form.accepted', { values: `${formatNumber(min)}–${formatNumber(max)}` }) : undefined;
  return (
    <Field label={descriptor.label} help={range} error={error ?? (typeof value !== 'number' ? t('sdr.form.valueRequired') : undefined)}>
      {(control) => (
        <NumberBox
          id={control.id}
          value={typeof value === 'number' ? value : null}
          accepts={accepts}
          onChange={onChange}
          describedBy={control['aria-describedby']}
          invalid={control['aria-invalid'] === true}
        />
      )}
    </Field>
  );
}

/**
 * The Bias-T: a switch that asks for confirmation before it powers the antenna input, or
 * `Unsupported` with the reason. It is switched on only by this decision, and the stored choice is
 * what the station applies when the device connects.
 */
function BiasTeeControl({
  caps,
  capabilitiesReady,
  on,
  error,
  onTurnOn,
  onTurnOff,
}: {
  readonly caps: SdrCapabilities | null;
  readonly capabilitiesReady: boolean;
  readonly on: boolean;
  readonly error: string | undefined;
  readonly onTurnOn: () => void;
  readonly onTurnOff: () => void;
}) {
  const { t, formatNumber } = useI18n();
  if (caps === null) {
    return (
      <>
        <p className="sdr-unavailable">{capabilitiesReady ? t('sdr.form.biasUnknown') : t('sdr.form.biasWaiting')}</p>
        {on && (
          <Switch label={t('sdr.form.biasSwitch')} help={t('sdr.form.biasStoredOn')} checked onChange={onTurnOff} />
        )}
      </>
    );
  }
  if (!caps.biasTee.supported) {
    return (
      <>
        <UnsupportedValue id="sdr-bias-unsupported" />
        <p className="sdr-unavailable">{t('sdr.form.biasUnsupported')}</p>
        {on && <Alert tone="attention">{t('sdr.form.biasStoredOnUnsupported')}</Alert>}
        {on && <Button onClick={onTurnOff}>{t('sdr.form.biasForgetStored')}</Button>}
      </>
    );
  }
  const { biasTee } = caps;
  return (
    <>
      <Switch
        label={t('sdr.form.biasSwitch')}
        help={t('sdr.form.biasHelp')}
        checked={on}
        onChange={(event) => {
          if (event.target.checked) onTurnOn();
          else onTurnOff();
        }}
      />
      <ul className="sdr-facts">
        {biasTee.voltageMv !== null && <li>{t('sdr.form.biasVoltage', { volts: formatNumber(biasTee.voltageMv / 1000) })}</li>}
        {biasTee.maxCurrentMa !== null && <li>{t('sdr.form.biasCurrent', { milliamps: formatNumber(biasTee.maxCurrentMa) })}</li>}
        <li>{biasTee.readback === true ? t('sdr.form.biasReadback') : t('sdr.form.biasCommanded')}</li>
        {biasTee.limitations.map((limit) => (
          <li key={limit} lang="en">
            {limit}
          </li>
        ))}
      </ul>
      {error !== undefined && <p className="field-error">{error}</p>}
    </>
  );
}

/**
 * The sample rate the receptions of this receiver need, the suggested one and a warning below the
 * need (task 296). Every number comes from the plugins' requirements and the receiver's rates.
 */
function RateAdvice({
  needs,
  suggested,
  current,
  below,
  show,
  onUse,
}: {
  readonly needs: ReceiverNeeds | null;
  readonly suggested: number | null;
  readonly current: number | null;
  readonly below: boolean;
  readonly show: (value: number) => string;
  readonly onUse: (value: number) => void;
}) {
  const { t } = useI18n();
  if (needs === null) return <p className="field-help field-full">{t('sdr.advice.reading')}</p>;
  if (needs.receptions.length === 0) return <p className="field-help field-full">{t('sdr.advice.noReception')}</p>;
  const receptions = needs.receptions.join(', ');
  return (
    <div className="field-full receiver-advice" role="status">
      {needs.minSampleRate === null ? (
        <p className="field-help">{t('sdr.advice.noRequirement', { receptions })}</p>
      ) : (
        <>
          <p className="field-help">{t('sdr.advice.need', { receptions, value: show(needs.minSampleRate) })}</p>
          {suggested === null ? (
            <Alert tone="attention">{t('sdr.advice.noRateMeets', { value: show(needs.minSampleRate) })}</Alert>
          ) : (
            <p className="field-help">
              {t('sdr.advice.suggested', { value: show(suggested) })}{' '}
              {current !== suggested && (
                <Button
                  size="small"
                  onClick={() => {
                    onUse(suggested);
                  }}
                >
                  {t('sdr.advice.useSuggested')}
                </Button>
              )}
            </p>
          )}
          {below && <Alert tone="attention">{t('sdr.advice.below', { value: show(needs.minSampleRate) })}</Alert>}
        </>
      )}
      {needs.unknownPlugins.length > 0 && (
        <p className="field-help">{t('sdr.advice.unknownPlugins', { plugins: needs.unknownPlugins.join(', ') })}</p>
      )}
    </div>
  );
}
