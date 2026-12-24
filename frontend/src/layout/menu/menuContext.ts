// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext, useContext } from 'react';

import type { AlertSeverity } from '../../api/alerts';
import type { InterfaceMode } from '../../shared/interfaceMode';
import type { ModuleId } from '../../shared/interfaceMode/registry';
import type { DeviceClass } from '../../shared/widgets/types';
import type { MenuItem, MenuVariantDefinition } from './variants';

/** What lies over the page; one at a time. */
export type MenuOverlay = 'menu' | 'palette' | 'more';

/** The alerts nobody acknowledged; `null` without the permission to read them, or before the station answered. */
export interface WaitingAlerts {
  readonly count: number;
  readonly severity: AlertSeverity | null;
  readonly unavailable: boolean;
}

export interface MenuState {
  readonly variant: MenuVariantDefinition;
  readonly device: DeviceClass;
  /** Every item the person may open, advanced ones included. */
  readonly items: readonly MenuItem[];
  /** The items of the current mode. */
  readonly visible: readonly MenuItem[];
  readonly current: ModuleId | null;
  readonly pins: readonly MenuItem[];
  /** The pins the person chose; `null` while the ones of the variant apply. */
  readonly ownPins: readonly string[] | null;
  readonly togglePin: (item: MenuItem) => void;
  readonly recent: readonly MenuItem[];
  readonly isOpen: (section: string) => boolean;
  readonly toggleSection: (section: string) => void;
  /** Icons only, by choice on a computer and always on a tablet. */
  readonly narrow: boolean;
  readonly toggleNarrow: () => void;
  readonly mode: InterfaceMode;
  readonly changeMode: (mode: InterfaceMode) => void;
  /** Screens of the Advanced mode the Simple menu does not list. */
  readonly hiddenCount: number;
  readonly overlay: MenuOverlay | null;
  /** The section to go to in the menu opened over the page. */
  readonly focusSection: string | null;
  readonly open: (overlay: MenuOverlay, section?: string) => void;
  readonly close: () => void;
}

export const MenuContext = createContext<MenuState | null>(null);

export function useMenu(): MenuState {
  const value = useContext(MenuContext);
  if (value === null) throw new Error('useMenu must be used inside the menu of the station');
  return value;
}

export const WaitingAlertsContext = createContext<WaitingAlerts | null>(null);

export function useWaitingAlerts(): WaitingAlerts | null {
  return useContext(WaitingAlertsContext);
}
