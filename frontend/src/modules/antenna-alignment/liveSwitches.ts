// SPDX-License-Identifier: GPL-3.0-or-later

import type { SdrCapabilities, SdrDevice, SdrDeviceStatus, SdrLiveSetting } from '../../api/types';

/**
 * The AGC and Bias-T switches of the Signal tab (task 262, ADR-029): whether the receiver has the
 * feature, the state it reports and why the switch cannot change now. Everything comes from the
 * capabilities the open device declares and the status it reports; a feature the unit lacks is
 * `Unsupported`, never an invented switch.
 */

/** Why a switch cannot change now. */
export type SwitchLock =
  /** No receiver is selected. */
  | 'noDevice'
  /** The receiver is not open. */
  | 'notOpen'
  /** Its capabilities were never read. */
  | 'capabilitiesUnknown'
  /** It was never configured: the SDR Manager sets its first settings. */
  | 'notConfigured'
  /** It streams and its driver does not accept this change while streaming. */
  | 'streaming'
  /** A running pipeline reads it and the station does not let this setting change under it now. */
  | 'pipeline';

export interface LiveSwitch {
  /** The unit has the feature; `null` while that is not known (not open, capabilities not read). */
  readonly supported: boolean | null;
  /** The state the device reports; `null` when not known. */
  readonly on: boolean | null;
  /** `null` when the switch may change now. */
  readonly lock: SwitchLock | null;
  /** The pipeline that holds the device: with no lock the change applies to its running reception. */
  readonly pipeline: string | null;
}

function isOpen(lifecycle: string | null): boolean {
  return lifecycle === 'connected' || lifecycle === 'streaming';
}

function unknown(lock: SwitchLock): LiveSwitch {
  return { supported: null, on: null, lock, pipeline: null };
}

/** The lock of a switch of an open, configured unit that has the feature. */
function lockOf(device: SdrDevice, lifecycle: string | null, streamingAllowed: boolean, setting: SdrLiveSetting): SwitchLock | null {
  const owner = device.availability.owner;
  if (lifecycle === 'streaming' && !streamingAllowed) return 'streaming';
  if (owner !== null && !(owner.liveSettings ?? []).includes(setting)) return 'pipeline';
  return null;
}

/** The common part: `null` when the switch can be described, otherwise the reason it cannot. */
function precondition(device: SdrDevice | null, status: SdrDeviceStatus | null, capabilities: SdrCapabilities | null): SwitchLock | null {
  if (device === null) return 'noDevice';
  if (!isOpen(status?.state.lifecycle ?? device.availability.lifecycle)) return 'notOpen';
  if (capabilities === null) return 'capabilitiesUnknown';
  return null;
}

/** The AGC switch. On means one of the declared AGC modes is applied; switching on applies the first. */
export function agcSwitchOf(device: SdrDevice | null, status: SdrDeviceStatus | null, capabilities: SdrCapabilities | null): LiveSwitch {
  const blocked = precondition(device, status, capabilities);
  if (blocked !== null || device === null || capabilities === null) return unknown(blocked ?? 'noDevice');
  const pipeline = device.availability.owner?.pipeline ?? null;
  if (capabilities.agcModes.length === 0) return { supported: false, on: null, lock: null, pipeline };
  const settings = status?.settings ?? null;
  if (settings === null) return { supported: true, on: null, lock: 'notConfigured', pipeline };
  const lifecycle = status?.state.lifecycle ?? device.availability.lifecycle;
  return {
    supported: true,
    on: (settings.agc?.mode ?? null) !== null,
    lock: lockOf(device, lifecycle, capabilities.streamingChanges.agc, 'agc'),
    pipeline,
  };
}

/** The Bias-T switch. Its state is the one the status reports (read back or last commanded). */
export function biasTeeSwitchOf(device: SdrDevice | null, status: SdrDeviceStatus | null, capabilities: SdrCapabilities | null): LiveSwitch {
  const blocked = precondition(device, status, capabilities);
  if (blocked !== null || device === null || capabilities === null) return unknown(blocked ?? 'noDevice');
  const pipeline = device.availability.owner?.pipeline ?? null;
  if (!capabilities.biasTee.supported) return { supported: false, on: null, lock: null, pipeline };
  if ((status?.settings ?? null) === null) return { supported: true, on: null, lock: 'notConfigured', pipeline };
  const lifecycle = status?.state.lifecycle ?? device.availability.lifecycle;
  return {
    supported: true,
    on: status?.biasTee?.enabled ?? null,
    lock: lockOf(device, lifecycle, capabilities.streamingChanges.biasTee, 'biasTee'),
    pipeline,
  };
}

/** The AGC request that switches it: the first declared mode, or off. */
export function agcRequest(capabilities: SdrCapabilities, on: boolean): { mode: string | null } {
  return { mode: on ? (capabilities.agcModes[0] ?? null) : null };
}
