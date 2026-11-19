// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import type { ApiClient } from '../../api/client';
import { isSdrStatusChanged } from '../../api/guards';
import type { SocketClient } from '../../api/socket';
import {
  SDR_STATUS_CHANNEL,
  type SdrAppliedGain,
  type SdrCapabilities,
  type SdrDevice,
  type SdrDeviceStatus,
  type SdrSettingsRequest,
} from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { liveGainOf, nextValue, requestFor, requestOfApplied, sameGain, type LiveGain } from './liveGain';
import { agcRequest, agcSwitchOf, biasTeeSwitchOf, type LiveSwitch } from './liveSwitches';

/** What the live gain needs from the application: the validated SDR control path of task 159. */
export interface LiveGainServices {
  readonly api: Pick<ApiClient, 'getSdrDeviceStatus' | 'getSdrCapabilities' | 'changeSdrSettings'>;
  readonly socket: Pick<SocketClient, 'subscribe'>;
}

/** Wait before a held button starts repeating, milliseconds. */
export const REPEAT_DELAY_MS = 450;
/**
 * Pause between two repeated steps after the previous one was answered, milliseconds. With one command
 * in flight at a time this bounds a held button to at most five commands a second, fewer when the
 * device is slow.
 */
export const REPEAT_INTERVAL_MS = 200;
/**
 * Milliseconds after the page's own reading of the device (its first read, or the answer of a command)
 * during which a status pushed by the `sdr.status` channel is ignored. The channel publishes at most once
 * per interface update interval and sends its latest message on subscription, so a push can be older than
 * the answer the page already has; after this window a push is taken (a change made elsewhere).
 */
export const PUSH_SETTLE_MS = 2_000;

/** Restores still on their way, by device: a page that opens right after another closed waits for them. */
const pendingRestores = new Map<string, Promise<unknown>>();

export interface LiveGainState {
  /** `loading` until the status and the capabilities were read; `error` when the status could not be read. */
  readonly phase: 'loading' | 'ready' | 'error';
  readonly gain: LiveGain;
  /** The stage the buttons move, when the receiver applies its gain by stage. */
  readonly stage: string | null;
  readonly setStage: (stage: string) => void;
  /** A command is on its way. */
  readonly pending: boolean;
  /** The last refusal or failure of a command; cleared by the next success. */
  readonly error: unknown;
  /** What the failed command was about: the gain buttons, or a switch. */
  readonly errorOf: 'gain' | 'switch' | null;
  /** The capabilities of the open device, once read (the Bias-T limits of the confirmation). */
  readonly capabilities: SdrCapabilities | null;
  /** One press, or the start of a hold (`direction` 1 up, -1 down). */
  readonly press: (direction: 1 | -1) => void;
  /** The button was let go: no further step is sent. */
  readonly release: () => void;
  /** The gain before the latest change (a hold counts as one); `null` before any change. */
  readonly previous: SdrAppliedGain | null;
  readonly restorePrevious: () => void;
  /** The gain the receiver had when the page opened, or the one the operator kept since. */
  readonly configured: SdrAppliedGain | null;
  /** The applied gain differs from `configured`: leaving the page puts `configured` back. */
  readonly tried: boolean;
  /** Keeps the applied gain: leaving the page no longer restores. */
  readonly keep: () => void;
  /** The operator kept a gain on this page. */
  readonly kept: boolean;
  /** The AGC switch (task 262): its support, its state and its lock. */
  readonly agc: LiveSwitch;
  /** Switches the AGC on (the first declared mode) or off. */
  readonly setAgc: (on: boolean) => void;
  /** The Bias-T switch (task 262); the page asks for a confirmation before switching it on. */
  readonly biasTee: LiveSwitch;
  /** Switches the Bias-T; never called by the page on its own (the Bias-T policy). */
  readonly setBiasTee: (on: boolean) => void;
}

/** The AGC mode applied (`null` for off), as the restore compares it. */
type AgcMode = string | null;

const NO_CAPABILITIES: SdrCapabilities | null = null;

/**
 * The live gain of one receiver. Every change goes through `PUT /api/v1/sdr/devices/{id}/settings`,
 * which validates it against the capabilities of the open device; the value shown is the one the
 * device reports after the change. One command is in flight at a time, so a page that closes during
 * a hold leaves the receiver at the last applied value. Unless the operator keeps a tried gain,
 * leaving the page (unmount, or the browser hiding it for good) sends the configured gain back.
 * Since task 262 the same holds for the AGC switch; the Bias-T switch is never sent back on its own.
 * While a pipeline receives, the device's `owner.liveSettings` (ADR-029) says what may change.
 */
export function useLiveGain(services: LiveGainServices, device: SdrDevice): LiveGainState {
  const { api, socket } = services;
  const lifecycle = device.availability.lifecycle;
  const loadCapabilities = useCallback(
    (signal: AbortSignal) => api.getSdrCapabilities(device.id, { signal }),
    // The life cycle is a key: an open device reports its capabilities again.
    // eslint-disable-next-line react-hooks/exhaustive-deps
    [api, device.id, lifecycle],
  );
  const capabilities = useRequest(loadCapabilities);
  const [stage, setStage] = useState<string | null>(null);
  const [pending, setPending] = useState(false);
  const [error, setError] = useState<unknown>(null);
  const [errorOf, setErrorOf] = useState<'gain' | 'switch' | null>(null);
  const [previous, setPrevious] = useState<SdrAppliedGain | null>(null);
  const [configured, setConfigured] = useState<SdrAppliedGain | null>(null);
  /** The AGC the receiver had when the page opened (or the one kept since); `undefined` before it was read. */
  const [configuredAgc, setConfiguredAgc] = useState<AgcMode | undefined>(undefined);
  const [kept, setKept] = useState(false);

  const inFlight = useRef(false);
  const alive = useRef(true);

  // The status: the page's own readings are the authority; a push of the channel is taken only when it
  // is newer than them (see PUSH_SETTLE_MS).
  const [own, setOwn] = useState<{ readonly value: SdrDeviceStatus; readonly at: number } | null>(null);
  const [pushed, setPushed] = useState<{ readonly value: SdrDeviceStatus; readonly at: number } | null>(null);
  const [loadError, setLoadError] = useState<unknown>(null);
  const ownAt = useRef(0);
  const acceptOwn = useCallback((fresh: SdrDeviceStatus) => {
    const at = Date.now();
    ownAt.current = at;
    setOwn({ value: fresh, at });
  }, []);

  // Read when the page opens (after a restore of a page that just closed) and when the life cycle changes.
  useEffect(() => {
    let active = true;
    const controller = new AbortController();
    const before = pendingRestores.get(device.id) ?? Promise.resolve();
    before
      .catch(() => undefined)
      .then(() => (active ? api.getSdrDeviceStatus(device.id, { signal: controller.signal }) : null))
      .then(
        (fresh) => {
          if (active && fresh !== null) {
            setLoadError(null);
            acceptOwn(fresh);
          }
        },
        (failure: unknown) => {
          if (active) setLoadError(failure);
        },
      );
    return () => {
      active = false;
      controller.abort();
    };
  }, [api, device.id, lifecycle, acceptOwn]);

  useEffect(
    () =>
      socket.subscribe(SDR_STATUS_CHANNEL, isSdrStatusChanged, {
        onEvent: (event) => {
          const mine = event.data.devices.find((entry) => entry.device === device.id);
          if (mine === undefined || inFlight.current || Date.now() - ownAt.current < PUSH_SETTLE_MS) return;
          setPushed({ value: mine, at: Date.now() });
        },
      }),
    [socket, device.id],
  );

  const value: SdrDeviceStatus | null = own === null ? null : pushed !== null && pushed.at > own.at ? pushed.value : own.value;
  const caps = capabilities.data?.capabilities ?? NO_CAPABILITIES;
  const gain = liveGainOf(device, value, caps, stage);
  const applied = value?.settings?.gain ?? null;
  const appliedSettings = value?.settings ?? null;
  const appliedAgc: AgcMode | undefined = appliedSettings === null ? undefined : (appliedSettings.agc?.mode ?? null);

  // The configured gain and AGC: the first applied ones this page saw.
  if (configured === null && applied !== null) setConfigured(applied);
  if (configuredAgc === undefined && appliedAgc !== undefined) setConfiguredAgc(appliedAgc);

  // The latest values, for the timers and the clean-up that outlive a render.
  const latest = useRef({ device, value, caps, stage, applied, configured, kept, appliedAgc, configuredAgc });
  useEffect(() => {
    latest.current = { device, value, caps, stage, applied, configured, kept, appliedAgc, configuredAgc };
  });
  const stepRef = useRef<(direction: 1 | -1, first: boolean) => void>(() => undefined);
  const holding = useRef<1 | -1 | null>(null);
  const timer = useRef<ReturnType<typeof setTimeout> | null>(null);
  const holdStart = useRef<SdrAppliedGain | null>(null);

  const clearTimer = () => {
    if (timer.current !== null) clearTimeout(timer.current);
    timer.current = null;
  };

  /** Reads the status again after a refusal, so the display stays on the real value. */
  const reread = useCallback(() => {
    api.getSdrDeviceStatus(device.id).then(
      (fresh) => {
        if (alive.current) acceptOwn(fresh);
      },
      () => undefined,
    );
  }, [api, device.id, acceptOwn]);

  const step = useCallback(
    (direction: 1 | -1, first: boolean) => {
      const now = latest.current;
      const live = liveGainOf(now.device, now.value, now.caps, now.stage);
      if (live.control === null || live.lock !== null || inFlight.current) return;
      const target = nextValue(live.control, direction);
      if (target === null) {
        holding.current = null;
        return;
      }
      if (first) holdStart.current = now.applied;
      inFlight.current = true;
      setPending(true);
      api.changeSdrSettings(now.device.id, { gain: requestFor(live.control, target) }).then(
        (answer) => {
          inFlight.current = false;
          if (!alive.current) return;
          setPending(false);
          setError(null);
          acceptOwn(answer);
          latest.current = { ...latest.current, value: answer, applied: answer.settings?.gain ?? null };
          if (first && holdStart.current !== null) setPrevious(holdStart.current);
          if (holding.current === direction) {
            timer.current = setTimeout(() => {
              stepRef.current(direction, false);
            }, first ? REPEAT_DELAY_MS : REPEAT_INTERVAL_MS);
          }
        },
        (failure: unknown) => {
          inFlight.current = false;
          holding.current = null;
          if (!alive.current) return;
          setPending(false);
          setError(failure);
          setErrorOf('gain');
          reread();
        },
      );
    },
    [api, reread, acceptOwn],
  );
  useEffect(() => {
    stepRef.current = step;
  }, [step]);

  const press = useCallback(
    (direction: 1 | -1) => {
      clearTimer();
      holding.current = direction;
      step(direction, true);
    },
    [step],
  );

  const release = useCallback(() => {
    holding.current = null;
    clearTimer();
  }, []);

  const send = useCallback(
    (target: SdrAppliedGain) => {
      const request = requestOfApplied(target);
      if (request === null || inFlight.current) return;
      const before = latest.current.applied;
      inFlight.current = true;
      setPending(true);
      api.changeSdrSettings(device.id, { gain: request }).then(
        (answer) => {
          inFlight.current = false;
          if (!alive.current) return;
          setPending(false);
          setError(null);
          acceptOwn(answer);
          setPrevious(before);
        },
        (failure: unknown) => {
          inFlight.current = false;
          if (!alive.current) return;
          setPending(false);
          setError(failure);
          setErrorOf('gain');
          reread();
        },
      );
    },
    [api, device.id, reread, acceptOwn],
  );

  const restorePrevious = useCallback(() => {
    if (previous !== null) send(previous);
  }, [previous, send]);

  /** One switch command (AGC or Bias-T): one command at a time, the answer is the value shown. */
  const command = useCallback(
    (request: SdrSettingsRequest) => {
      if (inFlight.current) return;
      inFlight.current = true;
      setPending(true);
      api.changeSdrSettings(device.id, request).then(
        (answer) => {
          inFlight.current = false;
          if (!alive.current) return;
          setPending(false);
          setError(null);
          acceptOwn(answer);
          latest.current = { ...latest.current, value: answer, applied: answer.settings?.gain ?? null, appliedAgc: answer.settings?.agc?.mode ?? null };
        },
        (failure: unknown) => {
          inFlight.current = false;
          if (!alive.current) return;
          setPending(false);
          setError(failure);
          setErrorOf('switch');
          reread();
        },
      );
    },
    [api, device.id, reread, acceptOwn],
  );

  const agc = agcSwitchOf(device, value, caps);
  const biasTee = biasTeeSwitchOf(device, value, caps);

  const setAgc = useCallback(
    (on: boolean) => {
      const now = latest.current;
      const state = agcSwitchOf(now.device, now.value, now.caps);
      if (now.caps === null || state.supported !== true || state.lock !== null) return;
      command({ agc: agcRequest(now.caps, on) });
    },
    [command],
  );

  const setBiasTee = useCallback(
    (on: boolean) => {
      const now = latest.current;
      const state = biasTeeSwitchOf(now.device, now.value, now.caps);
      if (state.supported !== true || state.lock !== null) return;
      command({ biasTee: on });
    },
    [command],
  );

  const keep = useCallback(() => {
    if (applied === null) return;
    setConfigured(applied);
    if (appliedAgc !== undefined) setConfiguredAgc(appliedAgc);
    setKept(true);
  }, [applied, appliedAgc]);

  // Leaving the page: the configured gain goes back unless the tried one was kept.
  useEffect(() => {
    alive.current = true;
    const restore = () => {
      const now = latest.current;
      const request: SdrSettingsRequest = {};
      // The AGC first: with the configured AGC on, the AGC sets the gain and no gain is sent back.
      const agcChanged = now.configuredAgc !== undefined && now.appliedAgc !== undefined && now.appliedAgc !== now.configuredAgc;
      if (agcChanged) request.agc = { mode: now.configuredAgc ?? null };
      const gainBack = now.configuredAgc === undefined || now.configuredAgc === null;
      if (gainBack && now.configured !== null && !sameGain(now.applied, now.configured)) {
        const gain = requestOfApplied(now.configured);
        if (gain !== null) request.gain = gain;
      }
      // The Bias-T is never switched by the page on its own (ADR-029): it stays as the operator left it.
      if (request.agc === undefined && request.gain === undefined) return;
      // The page is going away and nothing here waits for the answer; a page opened next waits for it.
      const id = now.device.id;
      const sent: Promise<unknown> = api
        .changeSdrSettings(id, request)
        .catch(() => undefined)
        .finally(() => {
          if (pendingRestores.get(id) === sent) pendingRestores.delete(id);
        });
      pendingRestores.set(id, sent);
      latest.current = { ...now, applied: request.gain === undefined ? now.applied : now.configured, appliedAgc: agcChanged ? now.configuredAgc : now.appliedAgc };
    };
    const onPageHide = (event: PageTransitionEvent) => {
      if (!event.persisted) restore();
    };
    window.addEventListener('pagehide', onPageHide);
    return () => {
      window.removeEventListener('pagehide', onPageHide);
      alive.current = false;
      holding.current = null;
      clearTimer();
      restore();
    };
  }, [api]);

  return {
    phase: own !== null && capabilities.status !== 'loading' ? 'ready' : loadError !== null ? 'error' : 'loading',
    gain,
    stage,
    setStage,
    pending,
    error,
    errorOf: error === null ? null : errorOf,
    capabilities: caps,
    press,
    release,
    previous,
    restorePrevious,
    configured,
    tried:
      (configured !== null && applied !== null && !sameGain(applied, configured)) ||
      (configuredAgc !== undefined && appliedAgc !== undefined && appliedAgc !== configuredAgc),
    keep,
    kept,
    agc,
    setAgc,
    biasTee,
    setBiasTee,
  };
}
