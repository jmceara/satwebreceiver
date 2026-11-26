// SPDX-License-Identifier: GPL-3.0-or-later

import { ArrowDown, ArrowUp, Minus, Plus, SlidersHorizontal } from 'lucide-react';
import { useEffect, useRef, useState, type KeyboardEvent, type ReactNode } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { AlignmentSignal, SdrAppliedGain, SdrDevice } from '../../api/types';
import { Can } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { MISSING_VALUE } from '../../components/Value';
import { useI18n } from '../../i18n/useI18n';
import { UnsupportedValue } from '../configuration/SdrDeviceForm';
import { deviceTitle } from '../sdr/SdrDeviceList';
import type { TonePlayer, TonePlayerFactory } from './alignmentTone';
import { QualityGauge, QualityLine } from './FieldGauge';
import { FieldSheet } from './FieldSheet';
import { FieldView } from './FieldView';
import {
  VITERBI_GOAL,
  loadThresholds,
  qualityOf,
  saveThresholds,
  thresholdsValid,
  viterbiPerFrame,
  wordOf,
  type QualityThresholds,
  type QualityWord,
} from './fieldQuality';
import { CONTINUOUS_STEP_DB, isOpen, nextValue, positionOf, type GainControl } from './liveGain';
import type { LiveSwitch } from './liveSwitches';
import { HISTORY_LIMIT, bestOf, trendOf, type Trend } from './signal';
import { useLiveGain, type LiveGainServices, type LiveGainState } from './useLiveGain';
import { useRunningSatellite } from './useRunningSatellite';
import { browserWakeRequest, type WakeRequest } from './useWakeLock';

/** What the field mode needs from the application. */
export interface FieldServices extends LiveGainServices {
  readonly api: LiveGainServices['api'] & Pick<ApiClient, 'recordAlignment' | 'getPipelines' | 'getSatellites'>;
}

/** Points of the score the trend needs to call a change (the score moves in whole percent). */
const TREND_THRESHOLD_PERCENT = 4;
/** Length of the vibration when the quality word improves, milliseconds. */
const VIBRATION_MS = 80;
/** The line of the last minute holds one reading a second, at most this many: a minute. In memory only, never stored. */
export const LAST_MINUTE_READINGS = 60;
/** Milliseconds between two readings of the line of the last minute. */
export const LAST_MINUTE_STEP_MS = 1000;

const TREND_ICONS = { rising: ArrowUp, falling: ArrowDown, steady: Minus, unknown: Minus } as const;
const WORD_ORDER: readonly QualityWord[] = ['weak', 'fair', 'good', 'excellent'];

/** Pitch of the tone for a score: 200 Hz at 0 %, 1200 Hz at 100 %; silence without a score. */
export function toneForPercent(percent: number | null): number | null {
  return percent === null ? null : Math.round(200 + (Math.min(100, Math.max(0, percent)) / 100) * 1000);
}

/** The browser features the field mode uses; tests give their own. */
export interface FieldDevice {
  /** Asks the screen to stay on; `null` when the browser cannot. */
  readonly wakeLock: WakeRequest;
  /** Vibrates; `null` when the browser cannot. */
  readonly vibrate: ((ms: number) => void) | null;
}

function browserDevice(): FieldDevice {
  const nav = typeof navigator === 'undefined' ? undefined : navigator;
  return {
    wakeLock: browserWakeRequest(),
    vibrate: nav !== undefined && typeof nav.vibrate === 'function' ? (ms) => nav.vibrate(ms) : null,
  };
}

export interface FieldSignalProps {
  readonly services: FieldServices;
  readonly device: SdrDevice | null;
  readonly signal: AlignmentSignal | null;
  readonly synchronized: boolean | null;
  readonly failed: boolean;
  readonly tone: TonePlayerFactory;
  /** Leaves the view, back to the full Signal page. */
  readonly onExit: () => void;
  /** Switches to the Point mode of the full-screen view; without it the Point button does nothing. */
  readonly onPoint?: (() => void) | undefined;
  readonly browser?: FieldDevice;
}

/**
 * The full-screen Signal mode of the phone (tasks 260 and 335), for a phone held in one hand, in sun or rain. In the shell of
 * the full-screen view: an arc gauge with the quality percent, its word, the thresholds and the best of the session; the
 * trend; the line of the last minute; the decoder figure Goestools users know against its goal and the spectrum SNR, each
 * saying where it comes from; at the bottom the live gain of the receiver within its declared limits and *Record this
 * position*. The tone, the vibration, the other controls of the receiver and the colour thresholds are in a bottom sheet.
 */
export function FieldSignal(props: FieldSignalProps) {
  const { device } = props;
  const satellite = useRunningSatellite(props.services, device?.id ?? null);
  if (device === null) return <FieldSignalView {...props} satellite={satellite} live={null} />;
  return <WithLive key={device.id} {...props} device={device} satellite={satellite} />;
}

/** The full-screen view while the list of receivers is read, or when it could not be: the shell is there from the start. */
export function FieldSignalWaiting({
  error,
  onRetry,
  onExit,
  onPoint,
  browser,
}: {
  readonly error?: unknown;
  readonly onRetry?: () => void;
  readonly onExit: () => void;
  readonly onPoint?: (() => void) | undefined;
  readonly browser?: FieldDevice;
}) {
  const { t } = useI18n();
  const [features] = useState<FieldDevice>(() => browser ?? browserDevice());
  return (
    <FieldView
      mode="signal"
      onMode={() => {
        onPoint?.();
      }}
      onExit={onExit}
      subtitle={t('antennaAlignment.field.title')}
      wake={features.wakeLock}
    >
      {onRetry === undefined ? <LoadingIndicator /> : <ErrorBlock error={error} onRetry={onRetry} />}
    </FieldView>
  );
}

/** The live gain of the receiver is read while the view is open; a change of receiver starts it again. */
function WithLive(props: FieldSignalProps & { readonly device: SdrDevice; readonly satellite: string | null }) {
  const live = useLiveGain(props.services, props.device);
  return <FieldSignalView {...props} live={live} />;
}

function FieldSignalView({
  services,
  device,
  signal,
  synchronized,
  failed,
  tone,
  onExit,
  onPoint,
  browser,
  satellite,
  live,
}: FieldSignalProps & { readonly satellite: string | null; readonly live: LiveGainState | null }) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const [features] = useState<FieldDevice>(() => browser ?? browserDevice());
  const [thresholds, setThresholds] = useState<QualityThresholds>(() => loadThresholds());
  // A chosen receiver that is not open receives nothing: no decoder figure is live.
  const receiverOpen = device === null || isOpen(device.availability.lifecycle);
  const score = qualityOf(signal, synchronized, thresholds, receiverOpen);
  const word = score === null ? null : wordOf(score.percent, thresholds);

  // The scores of this session, oldest first: the trend and the best follow them.
  // One entry per reading: `signal` is a new object once per poll.
  const [scores, setScores] = useState<readonly (number | null)[]>([]);
  const [scored, setScored] = useState<AlignmentSignal | null>(null);
  if (signal !== null && signal !== scored) {
    setScored(signal);
    setScores((current) => [...current, score?.percent ?? null].slice(-HISTORY_LIMIT));
  }
  const trend: Trend = trendOf(scores, TREND_THRESHOLD_PERCENT);
  const best = bestOf(scores);

  // The line of the last minute: one reading a second, at most a minute of them, in memory only.
  const [minute, setMinute] = useState<readonly (number | null)[]>([]);
  const lastReading = useRef<number | null>(null);
  const percent = score?.percent ?? null;
  useEffect(() => {
    if (signal === null) return;
    const now = Date.now();
    if (lastReading.current !== null && now - lastReading.current < LAST_MINUTE_STEP_MS) return;
    lastReading.current = now;
    setMinute((current) => [...current, percent].slice(-LAST_MINUTE_READINGS));
  }, [signal, percent]);

  // Opt-in tone and vibration, both off by default.
  const [sound, setSound] = useState(false);
  const [soundUnavailable, setSoundUnavailable] = useState(false);
  const player = useRef<TonePlayer | null>(null);
  const switchSound = (on: boolean) => {
    setSoundUnavailable(false);
    player.current?.stop();
    player.current = null;
    if (!on) {
      setSound(false);
      return;
    }
    const made = tone();
    if (made === null) {
      setSoundUnavailable(true);
      setSound(false);
      return;
    }
    player.current = made;
    setSound(true);
  };
  useEffect(
    () => () => {
      player.current?.stop();
      player.current = null;
    },
    [],
  );
  useEffect(() => {
    player.current?.setPitch(toneForPercent(score?.percent ?? null));
  }, [score?.percent, sound]);
  const [vibration, setVibration] = useState(false);
  const lastWord = useRef<QualityWord | null>(null);
  useEffect(() => {
    if (vibration && word !== null && lastWord.current !== null && WORD_ORDER.indexOf(word) > WORD_ORDER.indexOf(lastWord.current)) {
      features.vibrate?.(VIBRATION_MS);
    }
    lastWord.current = word;
  }, [word, vibration, features]);

  const viterbi = receiverOpen && signal?.decoder.state === 'available' ? viterbiPerFrame(signal.decoder.channelErrorRatePercent.value) : null;
  const snr = signal?.spectrum.state === 'measuring' ? signal.spectrum.snrDb : null;

  const [sheet, setSheet] = useState(false);
  const subtitle = [satellite, device === null ? t('antennaAlignment.fieldView.noReceiver') : deviceTitle(device, t('sdr.card.unknownModel'))]
    .filter((part): part is string => part !== null)
    .join(' · ');
  const quality = t('antennaAlignment.field.quality');
  const wordText = word === null ? t('antennaAlignment.field.noScore') : t(`antennaAlignment.field.words.${word}`);

  const options = (
    <button
      type="button"
      className="field-view-icon"
      aria-label={t('antennaAlignment.fieldView.options')}
      title={t('antennaAlignment.fieldView.options')}
      aria-haspopup="dialog"
      onClick={() => {
        setSheet(true);
      }}
      data-testid="field-options"
    >
      <Icon icon={SlidersHorizontal} />
    </button>
  );

  const dock = (
    <div className="field-dock" data-testid="field-dock">
      {device === null || live === null ? (
        <section className="field-gain">
          <div className="field-mode-label">{t('antennaAlignment.field.gain.title')}</div>
          <p className="field-message">{t('antennaAlignment.field.gain.lock.noDevice')}</p>
        </section>
      ) : (
        <Can permission="sdr.control">
          <section className="field-gain" aria-labelledby="field-gain-label" data-testid="field-gain">
            <GainControls live={live} />
          </section>
        </Can>
      )}
      <Can permission="sdr.control">
        <RecordButton services={services} device={device} />
      </Can>
      {device !== null && live !== null && (
        <Can permission="sdr.control">
          <GainExtras live={live} part="error" />
        </Can>
      )}
    </div>
  );

  const optionsSheet = (
    <FieldSheet
      open={sheet}
      title={t('antennaAlignment.fieldView.options')}
      closeLabel={t('common.close')}
      onClose={() => {
        setSheet(false);
      }}
    >
      <Switch
        label={t('antennaAlignment.field.sound')}
        help={t('antennaAlignment.field.soundHelp')}
        checked={sound}
        onChange={(event) => {
          switchSound(event.target.checked);
        }}
      />
      {soundUnavailable && <Alert tone="attention">{t('antennaAlignment.signal.soundUnavailable')}</Alert>}
      <Switch
        label={t('antennaAlignment.field.vibration')}
        help={features.vibrate === null ? t('antennaAlignment.field.vibrationUnavailable') : t('antennaAlignment.field.vibrationHelp')}
        checked={vibration}
        disabled={features.vibrate === null}
        onChange={(event) => {
          setVibration(event.target.checked);
        }}
      />
      {device !== null && live !== null && (
        <Can permission="sdr.control">
          <ReceiverOptions live={live} />
        </Can>
      )}
      <ThresholdsEditor
        value={thresholds}
        onSave={(next) => {
          // Applied at once; kept for the next visit when this browser lets the page store it.
          saveThresholds(next);
          setThresholds(next);
        }}
      />
      <Button variant="secondary" onClick={onExit} data-testid="field-full-page">
        {t('antennaAlignment.field.exit')}
      </Button>
    </FieldSheet>
  );

  return (
    <FieldView
      mode="signal"
      onMode={() => {
        onPoint?.();
      }}
      onExit={onExit}
      subtitle={subtitle}
      action={options}
      dock={dock}
      sheet={optionsSheet}
      wake={features.wakeLock}
    >
      <div className="field-signal" data-testid="field-mode">
        <section className="field-quality" aria-labelledby="field-quality-label">
          <div id="field-quality-label" className="field-mode-label field-quality-title">
            {quality}
          </div>
          <div
            className="field-gauge"
            role="meter"
            aria-labelledby="field-quality-label"
            aria-valuemin={0}
            aria-valuemax={100}
            aria-valuenow={score?.percent ?? 0}
            aria-valuetext={score === null || word === null ? t('antennaAlignment.field.noScore') : `${formatNumber(score.percent)}% ${wordText}`}
          >
            <QualityGauge percent={score?.percent ?? null} word={word} thresholds={thresholds} best={best} />
            <div className="field-gauge-readout">
              <div className={`field-percent field-word-${word ?? 'none'}`} data-testid="field-percent">
                {score === null ? MISSING_VALUE : `${formatNumber(score.percent)}%`}
              </div>
              <div className={`field-word field-word-${word ?? 'none'}`} data-testid="field-word">
                {wordText}
              </div>
            </div>
          </div>
          <p className="field-source" data-testid="field-source">
            {score === null
              ? signal === null
                ? failed
                  ? t('antennaAlignment.signal.failed')
                  : t('antennaAlignment.field.waiting')
                : t('antennaAlignment.field.noSource')
              : t(`antennaAlignment.field.source.${score.source}`)}
          </p>
        </section>

        <div className="field-trend">
          <span className={`field-trend-word field-trend-${trend}`} data-testid="field-trend">
            <Icon icon={TREND_ICONS[trend]} />
            {t(`antennaAlignment.signal.trend.${trend}`)}
          </span>
          <span data-testid="field-best">
            {t('antennaAlignment.field.best', { value: best === null ? MISSING_VALUE : `${formatNumber(best)}%` })}
          </span>
        </div>

        <div className="field-minute-block">
          <div className="field-mode-label">{t('antennaAlignment.fieldView.signalView.minute')}</div>
          <QualityLine scores={minute} slots={LAST_MINUTE_READINGS} />
        </div>

        <div className="field-tiles">
          <section className="field-tile" aria-labelledby="field-viterbi-label">
            <div id="field-viterbi-label" className="field-mode-label">
              {t('antennaAlignment.field.viterbi', { goal: formatNumber(VITERBI_GOAL) })}
            </div>
            <div className={`field-tile-value${viterbi === null ? '' : viterbi < VITERBI_GOAL ? ' field-ok' : ' field-bad'}`} data-testid="field-viterbi">
              {viterbi === null ? MISSING_VALUE : formatNumber(viterbi)}
            </div>
            <div className="field-mode-label">
              {viterbi === null
                ? t('antennaAlignment.field.viterbiNone')
                : viterbi < VITERBI_GOAL
                  ? t('antennaAlignment.field.viterbiGood')
                  : t('antennaAlignment.field.viterbiHigh')}
            </div>
            <div className="field-mode-label">{t('antennaAlignment.field.viterbiSource')}</div>
          </section>
          <section className="field-tile" aria-labelledby="field-snr-label">
            <div id="field-snr-label" className="field-mode-label">
              {t('antennaAlignment.field.snr')}
            </div>
            <div className="field-tile-value" data-testid="field-snr">
              {snr === null ? MISSING_VALUE : formatNumber(snr, { maximumFractionDigits: 1, minimumFractionDigits: 1 })}
            </div>
            <div className="field-mode-label">{t('antennaAlignment.field.snrSource')}</div>
            {snr === null && signal !== null && signal.spectrum.state !== 'measuring' && (
              <div className="field-mode-label">{t(`antennaAlignment.signal.spectrumState.${signal.spectrum.state}`)}</div>
            )}
          </section>
        </div>

        {device !== null && live !== null && (
          <Can permission="sdr.control">
            <GainExtras live={live} part="restore" />
          </Can>
        )}

        <p className="field-note">{t('antennaAlignment.field.indicator')}</p>
      </div>
    </FieldView>
  );
}

/** A whole applied gain as text: `32.8 dB`, `linearity 5`, `lna 12 dB, vga 4`. */
export function gainText(gain: SdrAppliedGain | null, formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string): string {
  if (gain === null) return MISSING_VALUE;
  const db = (value: number) => `${formatNumber(value, { maximumFractionDigits: 2 })} dB`;
  if ('overallDb' in gain) return db(gain.overallDb);
  if ('preset' in gain) return `${gain.preset} ${formatNumber(gain.index)}`;
  return gain.stages
    .map((stage) => `${stage.stage} ${stage.db === null ? (stage.index === null ? MISSING_VALUE : formatNumber(stage.index)) : db(stage.db)}`)
    .join(', ');
}

function controlValue(control: GainControl, value: number, formatNumber: (value: number, options?: Intl.NumberFormatOptions) => string): string {
  return control.unit === 'dB' ? `${formatNumber(value, { maximumFractionDigits: 2 })} dB` : formatNumber(value);
}

/** The text of the control the gain buttons move. */
function controlNameOf(control: GainControl | null, t: ReturnType<typeof useI18n>['t']): string {
  if (control === null) return '';
  if (control.kind === 'overall') return t('antennaAlignment.field.gain.overall');
  if (control.kind === 'preset') return t('antennaAlignment.field.gain.preset', { name: control.name ?? '' });
  return t('antennaAlignment.field.gain.stage', { name: control.name ?? '', unit: control.unit === 'dB' ? 'dB' : t('antennaAlignment.field.gain.index') });
}

/** The choice of the stage the buttons move, when the receiver applies its gain by stage. */
function StageChoice({ live }: { readonly live: LiveGainState }) {
  const { t } = useI18n();
  const { stages } = live.gain;
  if (stages.length <= 1) return null;
  return (
    <Field label={t('antennaAlignment.field.gain.stageChoice')}>
      {(fieldControl) => (
        <Select
          {...fieldControl}
          value={live.stage ?? stages[0]}
          onChange={(event) => {
            live.setStage(event.target.value);
          }}
        >
          {stages.map((name) => (
            <option key={name} value={name}>
              {name}
            </option>
          ))}
        </Select>
      )}
    </Field>
  );
}

/**
 * The gain buttons: the live gain (minus and plus within the receiver's limits) with the range under the value, and the
 * line that says what the receiver does (locked and why, at a limit, receiving). `beforeRow` sits between the title and the
 * buttons (the stage choice of the full page).
 */
function GainControls({ live, beforeRow }: { readonly live: LiveGainState; readonly beforeRow?: ReactNode }) {
  const { t, formatNumber } = useI18n();
  const { control, lock, pipeline } = live.gain;
  const down = control === null ? null : nextValue(control, -1);
  const up = control === null ? null : nextValue(control, 1);
  const atMin = control !== null && down === null;
  const atMax = control !== null && up === null;

  const handlers = (direction: 1 | -1, blocked: boolean) => ({
    onPointerDown: (event: { preventDefault: () => void; currentTarget: Element; pointerId: number }) => {
      event.preventDefault();
      if (blocked) return;
      try {
        event.currentTarget.setPointerCapture(event.pointerId);
      } catch {
        // Capture is a comfort for a finger that slides; without it the hold still stops on leave.
      }
      live.press(direction);
    },
    onPointerUp: live.release,
    onPointerCancel: live.release,
    onPointerLeave: live.release,
    onLostPointerCapture: live.release,
    onKeyDown: (event: KeyboardEvent) => {
      if ((event.key === 'Enter' || event.key === ' ') && !event.repeat) {
        event.preventDefault();
        if (!blocked) live.press(direction);
      }
    },
    onKeyUp: (event: KeyboardEvent) => {
      if (event.key === 'Enter' || event.key === ' ') live.release();
    },
    onBlur: live.release,
    onContextMenu: (event: { preventDefault: () => void }) => {
      event.preventDefault();
    },
  });

  let message: string;
  let warn = false;
  if (live.phase === 'loading') message = t('antennaAlignment.field.gain.loading');
  else if (live.phase === 'error') {
    warn = true;
    message = t('antennaAlignment.field.gain.statusFailed');
  } else if (lock !== null) {
    warn = true;
    message = t(`antennaAlignment.field.gain.lock.${lock}`, { pipeline: pipeline ?? '' });
  } else if (atMax) {
    warn = true;
    message = t('antennaAlignment.field.gain.atMax');
  } else if (atMin) {
    warn = true;
    message = t('antennaAlignment.field.gain.atMin');
  } else if (pipeline !== null) message = t('antennaAlignment.field.gain.receiving', { pipeline });
  else message = t('antennaAlignment.field.gain.live');

  return (
    <>
      <div className="field-gain-head">
        <span id="field-gain-label" className="field-mode-label">
          {t('antennaAlignment.field.gain.title')}
        </span>
        {control !== null && <span className="field-mode-label">{controlNameOf(control, t)}</span>}
      </div>
      {beforeRow}
      {control !== null && live.phase === 'ready' && (
        <div className="field-gain-row">
          <button
            type="button"
            className="field-gain-button"
            aria-label={t('antennaAlignment.field.gain.decrease')}
            aria-disabled={lock !== null || atMin}
            data-testid="gain-down"
            {...handlers(-1, lock !== null || atMin)}
          >
            <Icon icon={Minus} />
          </button>
          <div className="field-gain-value">
            <div className="field-gain-current" data-testid="gain-value" aria-live="polite">
              {controlValue(control, control.current, formatNumber)}
            </div>
            <div className="field-range" aria-hidden="true">
              <i style={{ left: `${String(positionOf(control) * 100)}%` }} />
            </div>
            <div className="field-range-labels">
              <span data-testid="gain-min">{t('antennaAlignment.field.gain.min', { value: controlValue(control, control.min, formatNumber) })}</span>
              <span data-testid="gain-max">{t('antennaAlignment.field.gain.max', { value: controlValue(control, control.max, formatNumber) })}</span>
            </div>
          </div>
          <button
            type="button"
            className="field-gain-button"
            aria-label={t('antennaAlignment.field.gain.increase')}
            aria-disabled={lock !== null || atMax}
            data-testid="gain-up"
            {...handlers(1, lock !== null || atMax)}
          >
            <Icon icon={Plus} />
          </button>
        </div>
      )}
      <p className={`field-message${warn ? ' field-warn' : ''}`} data-testid="gain-message">
        {message}
      </p>
    </>
  );
}

/**
 * What follows the gain buttons: the refusal with its reason, *Restore* and *Keep*, and what happens to the gain on leaving.
 * The full-screen view shows the refusal in its dock (`error`) and the rest with the readings (`restore`).
 */
function GainExtras({ live, part = 'all' }: { readonly live: LiveGainState; readonly part?: 'all' | 'error' | 'restore' }) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const { control, lock } = live.gain;
  const showError = part !== 'restore';
  const showRestore = part !== 'error';
  return (
    <div className="field-gain-extras">
      {showRestore && control?.continuous === true && (
        <p className="field-note">{t('antennaAlignment.field.gain.continuous', { step: formatNumber(CONTINUOUS_STEP_DB) })}</p>
      )}
      {showError && live.error !== null && (
        <Alert tone="error" title={live.errorOf === 'switch' ? t('antennaAlignment.field.switches.refused') : t('antennaAlignment.field.gain.refused')}>
          {presentApiError(live.error, i18n).message}
        </Alert>
      )}
      {showRestore && control !== null && (
        <>
          <div className="field-gain-actions">
            <Button disabled={live.previous === null || live.pending || lock !== null} onClick={live.restorePrevious} data-testid="gain-restore">
              {t('antennaAlignment.field.gain.restore', { value: gainText(live.previous, formatNumber) })}
            </Button>
            <Button variant="primary" disabled={!live.tried} onClick={live.keep} data-testid="gain-keep">
              {t('antennaAlignment.field.gain.keep')}
            </Button>
          </div>
          <p className="field-note" data-testid="gain-persistence">
            {live.tried
              ? t('antennaAlignment.field.gain.willRestore', { value: gainText(live.configured, formatNumber) })
              : live.kept
                ? t('antennaAlignment.field.gain.kept', { value: gainText(live.configured, formatNumber) })
                : t('antennaAlignment.field.gain.persistence')}
          </p>
        </>
      )}
    </div>
  );
}

/** The receiver controls of the bottom sheet: which stage the buttons move, and the AGC and Bias-T switches (task 335). */
function ReceiverOptions({ live }: { readonly live: LiveGainState }) {
  const { t } = useI18n();
  return (
    <div className="field-receiver-options" role="group" aria-label={t('antennaAlignment.fieldView.signalView.receiverOptions')}>
      <StageChoice live={live} />
      {live.phase === 'ready' && <ReceiverSwitches live={live} />}
    </div>
  );
}

/**
 * The receiver controls of the Signal tab: the live gain (minus and plus within the receiver's limits)
 * and, since task 262, the AGC and Bias-T switches, each with the reason when it is locked. While a
 * pipeline receives, what the station lets change applies to the running reception (ADR-029).
 */
export function ReceiverPanel({ services, device }: { readonly services: Pick<FieldServices, 'api' | 'socket'>; readonly device: SdrDevice }) {
  const live = useLiveGain(services, device);
  return (
    <section className="field-gain" aria-labelledby="field-gain-label" data-testid="field-gain">
      <GainControls live={live} beforeRow={<StageChoice live={live} />} />
      <GainExtras live={live} />
      {live.phase === 'ready' && <ReceiverSwitches live={live} />}
    </section>
  );
}

/** The AGC and Bias-T switches, drawn from the capabilities of the open device (task 262). */
function ReceiverSwitches({ live }: { readonly live: LiveGainState }) {
  const { t, formatNumber } = useI18n();
  const [confirmBias, setConfirmBias] = useState(false);
  const biasTee = live.capabilities?.biasTee ?? null;
  const limits: string[] = [];
  if (biasTee?.voltageMv != null) limits.push(t('sdr.form.biasVoltage', { volts: formatNumber(biasTee.voltageMv / 1000) }));
  if (biasTee?.maxCurrentMa != null) limits.push(t('sdr.form.biasCurrent', { milliamps: formatNumber(biasTee.maxCurrentMa) }));
  limits.push(...(biasTee?.limitations ?? []));
  return (
    <div className="field-switches" role="group" aria-labelledby="field-switches-label" data-testid="field-switches">
      <span id="field-switches-label" className="field-mode-label">
        {t('antennaAlignment.field.switches.title')}
      </span>
      <SwitchRow
        testId="field-agc"
        label={t('antennaAlignment.field.switches.agc')}
        help={t('antennaAlignment.field.switches.agcHelp')}
        unsupported={t('antennaAlignment.field.switches.agcUnsupported')}
        state={live.agc}
        pending={live.pending}
        onChange={(on) => {
          live.setAgc(on);
        }}
      />
      <SwitchRow
        testId="field-bias"
        label={t('antennaAlignment.field.switches.biasTee')}
        help={t('antennaAlignment.field.switches.biasTeeHelp')}
        unsupported={t('antennaAlignment.field.switches.biasTeeUnsupported')}
        state={live.biasTee}
        pending={live.pending}
        onChange={(on) => {
          // Switching on powers the antenna input: the same confirmation as the SDR Manager.
          if (on) setConfirmBias(true);
          else live.setBiasTee(false);
        }}
      />
      <ConfirmDialog
        open={confirmBias}
        tone="danger"
        title={t('sdr.form.biasConfirmTitle')}
        message={
          <>
            <p>{t('sdr.form.biasConfirmText')}</p>
            {limits.length > 0 && (
              <ul data-testid="field-bias-limits">
                {limits.map((limit) => (
                  <li key={limit}>{limit}</li>
                ))}
              </ul>
            )}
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
          live.setBiasTee(true);
        }}
      />
    </div>
  );
}

interface SwitchRowProps {
  readonly testId: string;
  readonly label: string;
  readonly help: string;
  readonly unsupported: string;
  readonly state: LiveSwitch;
  readonly pending: boolean;
  readonly onChange: (on: boolean) => void;
}

/** One switch: `Unsupported` without the feature, the state the device reports, the reason of a lock. */
function SwitchRow({ testId, label, help, unsupported, state, pending, onChange }: SwitchRowProps) {
  const { t } = useI18n();
  if (state.supported === false) {
    return (
      <div className="field-switch" data-testid={testId}>
        <span className="field-mode-label">{label}</span>
        <UnsupportedValue id={`${testId}-unsupported`} />
        <p className="field-note">{unsupported}</p>
      </div>
    );
  }
  let note: string | null = null;
  if (state.lock !== null) note = t(`antennaAlignment.field.switches.lock.${state.lock}`, { pipeline: state.pipeline ?? '' });
  else if (state.on === null) note = t('antennaAlignment.field.switches.unknown');
  else if (state.pipeline !== null) note = t('antennaAlignment.field.switches.receiving', { pipeline: state.pipeline });
  return (
    <div className="field-switch" data-testid={testId}>
      <Switch
        label={label}
        help={help}
        checked={state.on === true}
        disabled={state.lock !== null || state.on === null || pending}
        onChange={(event) => {
          onChange(event.target.checked);
        }}
      />
      {note !== null && <p className={`field-note${state.lock === null ? '' : ' field-warn'}`}>{note}</p>}
    </div>
  );
}

/** Records the position with what the server reads now, the gain included. */
function RecordButton({ services, device }: { readonly services: FieldServices; readonly device: SdrDevice | null }) {
  const i18n = useI18n();
  const { t, formatNumber, formatDateTime } = i18n;
  const [state, setState] = useState<{ pending: boolean; done: { id: number; at: string; gain: SdrAppliedGain | null } | null; error: unknown }>({
    pending: false,
    done: null,
    error: null,
  });
  return (
    <div className="field-record">
      <Button
        variant="primary"
        size="large"
        block
        disabled={state.pending}
        data-testid="field-record"
        onClick={() => {
          setState((s) => ({ ...s, pending: true, error: null }));
          services.api.recordAlignment(device === null ? {} : { device: device.id }).then(
            (entry) => {
              setState({ pending: false, done: { id: entry.id, at: entry.recordedAt, gain: entry.gain ?? null }, error: null });
            },
            (error: unknown) => {
              setState({ pending: false, done: null, error });
            },
          );
        }}
      >
        {t('antennaAlignment.field.record')}
      </Button>
      {state.done !== null && (
        <p className="field-note" data-testid="field-recorded" role="status">
          {t('antennaAlignment.field.recorded', {
            id: formatNumber(state.done.id),
            time: Number.isNaN(new Date(state.done.at).getTime()) ? state.done.at : formatDateTime(new Date(state.done.at), 'utc'),
            gain: gainText(state.done.gain, formatNumber),
          })}
        </p>
      )}
      {state.error !== null && <Alert tone="error">{presentApiError(state.error, i18n).message}</Alert>}
    </div>
  );
}

/** The thresholds of the words and colours, kept in this browser. */
function ThresholdsEditor({ value, onSave }: { readonly value: QualityThresholds; readonly onSave: (next: QualityThresholds) => void }) {
  const { t } = useI18n();
  const [draft, setDraft] = useState({ fair: String(value.fair), good: String(value.good), excellent: String(value.excellent) });
  const parsed: QualityThresholds = { fair: Number(draft.fair), good: Number(draft.good), excellent: Number(draft.excellent) };
  const valid = thresholdsValid(parsed);
  return (
    <details className="field-thresholds" open>
      <summary>{t('antennaAlignment.field.thresholds.title')}</summary>
      <p className="field-note">{t('antennaAlignment.field.thresholds.help')}</p>
      <div className="field-threshold-inputs">
        {(['fair', 'good', 'excellent'] as const).map((name) => (
          <Field key={name} label={t(`antennaAlignment.field.thresholds.${name}`)}>
            {(control) => (
              <Input
                {...control}
                inputMode="numeric"
                value={draft[name]}
                onChange={(event) => {
                  setDraft((current) => ({ ...current, [name]: event.target.value }));
                }}
              />
            )}
          </Field>
        ))}
      </div>
      {!valid && <p className="field-message field-warn">{t('antennaAlignment.field.thresholds.invalid')}</p>}
      <Button
        disabled={!valid}
        onClick={() => {
          onSave(parsed);
        }}
      >
        {t('antennaAlignment.field.thresholds.save')}
      </Button>
    </details>
  );
}
