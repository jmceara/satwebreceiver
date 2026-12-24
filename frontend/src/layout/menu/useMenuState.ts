// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useMemo, useRef, useState, useSyncExternalStore } from 'react';
import { useLocation } from 'react-router';

import { usePermissions } from '../../app/permissions';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { useInterfaceMode, type InterfaceMode } from '../../shared/interfaceMode';
import type { ModuleId } from '../../shared/interfaceMode/registry';
import { useOptionalPreferencesService, type MenuPreferences, type MenuVariant } from '../../shared/preferences';
import { useDeviceClass } from '../../shared/widgets/deviceClass';
import type { MenuOverlay, MenuState } from './menuContext';
import { readRecent, storeRecent, withRecent } from './recentPages';
import { itemsOf, MENU_VARIANT_DATA, menuModuleAt, shownItems, type MenuItem } from './variants';

const NOTHING = () => () => undefined;
const NO_STATE = () => null;
const RECENT_SHOWN = 4;
/** The mark of the history entry an overlay adds, so that Back closes it. */
const OVERLAY_MARK = 'swrOverlay';

function historyMark(): boolean {
  const state: unknown = window.history.state;
  return typeof state === 'object' && state !== null && OVERLAY_MARK in state;
}

/** The variant in use. Without the preference service (a screen rendered alone) the menu is the classic one, which needs no choice. */
export function useMenuVariant(): MenuVariant {
  const service = useOptionalPreferencesService();
  const state = useSyncExternalStore(service?.subscribe ?? NOTHING, service?.getSnapshot ?? NO_STATE);
  return state?.effective.menuVariant ?? 'classic';
}

/** One overlay at a time over the page. Opening the first adds an entry to the history of the browser, so *Back* closes it. */
function useOverlay(address: string) {
  const [shown, setShown] = useState<{ readonly overlay: MenuOverlay; readonly section: string | null } | null>(null);
  const [seen, setSeen] = useState(address);
  if (seen !== address) {
    setSeen(address);
    setShown(null);
  }
  const isOpen = shown !== null;
  // Where the focus was before the first overlay; it returns there unless the overlay led to another page.
  const trigger = useRef<HTMLElement | null>(null);
  const restore = useRef(false);
  useEffect(() => {
    if (!isOpen) {
      const target = trigger.current;
      trigger.current = null;
      if (restore.current && target !== null && document.contains(target)) target.focus();
      restore.current = false;
      return undefined;
    }
    const back = () => {
      if (historyMark()) return;
      restore.current = true;
      setShown(null);
    };
    window.addEventListener('popstate', back);
    return () => {
      window.removeEventListener('popstate', back);
    };
  }, [isOpen]);
  const open = useCallback((overlay: MenuOverlay, section?: string) => {
    trigger.current ??= document.activeElement instanceof HTMLElement ? document.activeElement : null;
    if (!historyMark()) window.history.pushState({ ...(window.history.state as object | null), [OVERLAY_MARK]: true }, '');
    setShown({ overlay, section: section ?? null });
  }, []);
  const close = useCallback(() => {
    restore.current = true;
    setShown(null);
    if (historyMark()) window.history.back();
  }, []);
  return { shown, open, close };
}

/** The state of the new menus: the choices of the person, what the mode and the permissions show, and what lies over the page. */
export function useMenuState(chosen: MenuVariant): MenuState {
  const { t } = useI18n();
  const { pathname, search } = useLocation();
  const granted = usePermissions();
  const { mode, setMode } = useInterfaceMode();
  const device = useDeviceClass();
  const toasts = useToast();
  const service = useOptionalPreferencesService();
  const preferences = useSyncExternalStore(service?.subscribe ?? NOTHING, service?.getSnapshot ?? NO_STATE);
  const menu = preferences?.document?.menu;
  const variant = MENU_VARIANT_DATA[chosen === 'classic' ? 'story' : chosen];
  const { shown, open, close } = useOverlay(`${pathname}${search}`);

  const save = useCallback(
    (patch: MenuPreferences) => {
      service?.update({ menu: { ...(service.getSnapshot().document?.menu ?? {}), ...patch } });
    },
    [service],
  );

  const current = menuModuleAt(pathname);
  const [recentIds, setRecentIds] = useState<readonly ModuleId[]>(readRecent);
  const [recorded, setRecorded] = useState<ModuleId | null>(null);
  if (current !== recorded) {
    setRecorded(current);
    if (current !== null && current !== 'dashboard') setRecentIds(withRecent(recentIds, current));
  }
  useEffect(() => {
    storeRecent(recentIds);
  }, [recentIds]);

  const items = useMemo(() => itemsOf(variant, granted), [variant, granted]);
  const visible = useMemo(() => shownItems(items, mode, current), [items, mode, current]);
  const ownPins = menu?.pins ?? null;
  const pinIds = ownPins ?? variant.defaultPins;
  const pick = (ids: readonly string[]) => ids.flatMap((id) => items.filter((item) => item.id === id));
  const openSections = menu?.openGroups ?? variant.defaultOpen;
  const narrowChoice = menu?.collapsed ?? false;

  return {
    variant,
    device,
    items,
    visible,
    current,
    // A pin or a recent page is a choice of the person: it stays in the Simple mode, with the page it opens under its notice.
    pins: pick(pinIds),
    ownPins,
    togglePin: (item: MenuItem) => {
      const pinned = pinIds.includes(item.id);
      const next = pinned ? pinIds.filter((id) => id !== item.id) : [...pinIds, item.id];
      save({ pins: next, ...(next.length === 1 && !pinned && !openSections.includes('pins') ? { openGroups: [...openSections, 'pins'] } : {}) });
      toasts.notify({ role: 'success', message: t(pinned ? 'menu.unpinned' : 'menu.pinned', { name: t(item.labelKey) }) });
    },
    recent: pick(recentIds).slice(0, RECENT_SHOWN),
    isOpen: (section: string) => openSections.includes(section),
    toggleSection: (section: string) => {
      save({ openGroups: openSections.includes(section) ? openSections.filter((id) => id !== section) : [...openSections, section] });
    },
    narrow: device === 'tablet' || (device === 'pc' && narrowChoice),
    toggleNarrow: () => {
      if (shown !== null) close();
      save({ collapsed: !narrowChoice });
    },
    mode,
    changeMode: (next: InterfaceMode) => {
      if (next === mode) return;
      setMode(next);
      toasts.notify({ role: 'info', message: t(next === 'advanced' ? 'menu.nowAdvanced' : 'menu.nowSimple') });
    },
    hiddenCount: items.filter((item) => item.advanced).length,
    overlay: shown?.overlay ?? null,
    focusSection: shown?.section ?? null,
    open: (overlay: MenuOverlay, section?: string) => {
      if (section !== undefined && !openSections.includes(section)) save({ openGroups: [...openSections, section] });
      open(overlay, section);
    },
    close,
  };
}
