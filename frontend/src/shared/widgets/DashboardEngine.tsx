// SPDX-License-Identifier: GPL-3.0-or-later

import { Plus, Redo2, RotateCcw, Undo2 } from 'lucide-react';
import {
  UNSAFE_DataRouterContext,
  useBlocker,
} from 'react-router';
import {
  useCallback,
  useContext,
  useEffect,
  useId,
  useMemo,
  useRef,
  useState,
  type KeyboardEvent,
  type PointerEvent,
  type ReactNode,
} from 'react';

import { HISTORY_RANGES } from '../../api/metricsHistory';
import { usePermissions } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { cx } from '../../components/cx';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Icon } from '../../components/Icon';
import { EditIcon } from '../../components/stationIcons';
import { Tabs } from '../../components/Tabs';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { usePageCommand } from '../pageCommands';
import type { DashboardPreset } from '../preferences';
import { useDeviceClass } from './deviceClass';
import { pairSmall, type PairedPlace } from './grid';
import {
  addInstance,
  displayGrid,
  followPc,
  gridOf,
  hasOwnGrid,
  hidePlace,
  hiddenOn,
  materialize,
  movePlace,
  nextInstanceId,
  orderPlace,
  removeInstance,
  resizePlace,
  setOptions,
  showPlace,
  toStored,
  type EditContext,
  type SizeOfInstance,
} from './layout';
import { OptionsDialog } from './OptionsDialog';
import { Picker, type HiddenInstance } from './Picker';
import {
  defaultOptions,
  isDrawn,
  visibilityOf,
  UNKNOWN_SIZE,
  type Environment,
  type WidgetRegistry,
  type WidgetVisibility,
} from './registry';
import { applyEdit, beginSession, isDirty, redo, undo, type EditSession } from './session';
import { useDashboardStore } from './useDashboardStore';
import { DashboardLookContext } from './look';
import { PageActionsContext, type PageActions } from './pageActions';
import { DEFAULT_PAGE_RANGE, PageSettingsContext } from './pageSettings';
import { WidgetBody } from './WidgetBody';
import { WidgetFrame, type FrameActions } from './WidgetFrame';
import {
  COLUMNS,
  type DashboardLayout,
  type DashboardStyleDefinition,
  type DeviceClass,
  type PageLayout,
  type PageRange,
  type PageSettings,
  type Place,
  type WidgetDefinition,
  type WidgetOptions,
} from './types';

/** Smallest row height and gap, in pixels, of each density (ADR-044 decision 2): a row grows with its content, so no box scrolls inside. */
const METRICS = { comfortable: { row: 42, gap: 16 }, compact: { row: 40, gap: 12 }, phone: { row: 40, gap: 12 } } as const;

/** The gaps of style B in its approved mockup. */
const ANALYTICS_METRICS = { comfortable: { row: 42, gap: 14 }, phone: { row: 40, gap: 10 } } as const;

/** The gaps of style A in its approved mockup, the same at the three sizes. */
const MISSION_METRICS = { compact: { row: 46, gap: 12 }, comfortable: { row: 50, gap: 16 } } as const;

/** The gaps of style C in its approved mockup, the same at the three sizes. */
const CHAIN_METRICS = { compact: { row: 40, gap: 12 }, comfortable: { row: 46, gap: 16 } } as const;

const ARROWS: Readonly<Record<string, readonly [number, number]>> = {
  ArrowLeft: [-1, 0],
  ArrowRight: [1, 0],
  ArrowUp: [0, -1],
  ArrowDown: [0, 1],
};

interface Gesture {
  readonly kind: 'move' | 'resize';
  readonly id: string;
  /** The page when the gesture began; every preview is made from it. */
  readonly origin: PageLayout;
  readonly preview: PageLayout;
  readonly via: 'pointer' | 'keyboard';
  readonly startX: number;
  readonly startY: number;
  readonly from: Place;
}

type Confirmation = { readonly kind: 'preset'; readonly preset: DashboardPreset } | { readonly kind: 'reset' } | { readonly kind: 'device' } | { readonly kind: 'discard' };

const NO_SETTINGS: PageSettings = {};

const RANGE_LABELS: Readonly<Record<PageRange, TranslationKey>> = {
  '15m': 'charts.range.m15',
  '1h': 'charts.range.h1',
  '6h': 'charts.range.h6',
  '24h': 'charts.range.h24',
  '7d': 'charts.range.d7',
};
const EMPTY_PAGE: PageLayout = { widgets: [], grids: { pc: [] } };

function withPage(layout: DashboardLayout, pageId: string, page: PageLayout): DashboardLayout {
  return { ...layout, pages: { ...layout.pages, [pageId]: page } };
}

/** Closes a navigation away from an edit that is not saved: asks first. Rendered only while there is something to lose. */
function NavigationGuard() {
  const { t } = useI18n();
  const blocker = useBlocker(({ currentLocation, nextLocation }) => currentLocation.pathname !== nextLocation.pathname);
  useEffect(() => {
    const warn = (event: BeforeUnloadEvent) => {
      event.preventDefault();
    };
    window.addEventListener('beforeunload', warn);
    return () => {
      window.removeEventListener('beforeunload', warn);
    };
  }, []);
  return (
    <ConfirmDialog
      open={blocker.state === 'blocked'}
      title={t('widgets.discard.leaveTitle')}
      message={t('widgets.discard.leaveText')}
      confirmLabel={t('widgets.discard.leave')}
      cancelLabel={t('widgets.discard.keep')}
      closeLabel={t('common.close')}
      onConfirm={() => {
        blocker.proceed?.();
      }}
      onCancel={() => {
        blocker.reset?.();
      }}
    />
  );
}

/** The controls of the page, drawn with its settings and the actions that change them. */
function Controls({ draw, settings, actions }: { readonly draw: (settings: PageSettings, actions: PageActions) => ReactNode; readonly settings: PageSettings; readonly actions: PageActions }) {
  return draw(settings, actions);
}

/**
 * The widget engine (task 408): reads the layout of the person for a style, places the widgets on the grid of
 * the device class, and offers edit mode. A style is data; the content of a widget is its own component.
 */
export function DashboardEngine({
  style,
  registry,
  lead,
  controls,
  tail,
  note,
  header,
  onRange,
}: {
  readonly style: DashboardStyleDefinition;
  readonly registry: WidgetRegistry;
  /** The row above the grid, for a style with the `story` chrome: the heading of the page, what follows the range, and the end. */
  readonly lead?: ReactNode;
  readonly controls?: ReactNode | ((settings: PageSettings, actions: PageActions) => ReactNode);
  readonly tail?: ReactNode;
  /** Between that row and the grid: the zoom that every chart of the page follows. */
  readonly note?: ReactNode | ((settings: PageSettings) => ReactNode);
  /** Above everything, on every page (the health of the station in the `analytics` chrome); it may open a page and a widget of it. */
  readonly header?: (open: (pageId: string, widgetId: string) => void) => ReactNode;
  /** The person picked a range of the page. */
  readonly onRange?: () => void;
}) {
  const { t, has } = useI18n();
  const deviceClass = useDeviceClass();
  const permissions = usePermissions();
  const store = useDashboardStore(style.id);
  const inDataRouter = useContext(UNSAFE_DataRouterContext) !== null;
  const hintId = useId();
  const pagesId = useId();

  const environment = useMemo<Environment>(() => ({ can: (permission) => permissions.has(permission) }), [permissions]);
  const [pageId, setPageId] = useState(style.pages[0]?.id ?? 'main');
  const [session, setSession] = useState<EditSession | null>(null);
  const [gesture, setGesture] = useState<Gesture | null>(null);
  const gestureRef = useRef<Gesture | null>(null);
  const [picker, setPicker] = useState(false);
  const [optionsFor, setOptionsFor] = useState<string | null>(null);
  const [confirmation, setConfirmation] = useState<Confirmation | null>(null);
  const [announcement, setAnnouncement] = useState('');
  const [saved, setSaved] = useState(false);
  const [saving, setSaving] = useState(false);
  const gridRef = useRef<HTMLDivElement>(null);
  const addRef = useRef<HTMLButtonElement>(null);
  const focusAfter = useRef<string | null>(null);

  /** The widget the header asked for: brought into view once its page is drawn. */
  const [shown, setShown] = useState<{ readonly id: string } | null>(null);
  useEffect(() => {
    if (shown === null) return;
    const box = gridRef.current?.querySelector<HTMLElement>(`[data-widget-id="${CSS.escape(shown.id)}"]`) ?? gridRef.current;
    box?.scrollIntoView({ block: 'center' });
    box?.querySelector<HTMLElement>('[tabindex="0"], button, a')?.focus({ preventScroll: true });
  }, [shown]);

  const editing = session !== null;
  const look = style.chrome?.mission === true ? 'mission' : style.chrome?.analytics === true ? 'analytics' : style.chrome?.chain === true ? 'chain' : 'story';
  const density = store.density ?? style.defaultDensity;
  const metrics = look === 'mission' ? MISSION_METRICS[density] : look === 'chain' ? CHAIN_METRICS[density] : look === 'analytics' && (deviceClass === 'phone' || density === 'comfortable') ? ANALYTICS_METRICS[deviceClass === 'phone' ? 'phone' : 'comfortable'] : deviceClass === 'phone' ? METRICS.phone : METRICS[density];
  const live = useMemo(
    () => materialize(style, registry, store.stored, store.stationPreset),
    [style, registry, store.stored, store.stationPreset],
  );
  const layout = session?.draft ?? live;
  const page = layout.pages[pageId] ?? EMPTY_PAGE;

  const sizeOf = useMemo<SizeOfInstance>(() => {
    const types = new Map(page.widgets.map((widget) => [widget.id, widget.type]));
    return (id, target) => (registry.get(types.get(id) ?? '')?.sizes ?? UNKNOWN_SIZE)[target];
  }, [page.widgets, registry]);

  const visibilities = useMemo(() => {
    const map = new Map<string, WidgetVisibility>();
    for (const widget of page.widgets) map.set(widget.id, visibilityOf(registry.get(widget.type), environment, style.offers));
    return map;
  }, [page.widgets, registry, environment, style.offers]);
  const ignored = useMemo(
    () => new Set(page.widgets.filter((widget) => !isDrawn(visibilities.get(widget.id) ?? 'unknown')).map((widget) => widget.id)),
    [page.widgets, visibilities],
  );
  const context = useMemo<EditContext>(() => ({ sizeOf, ignored }), [sizeOf, ignored]);

  const shownPage = gesture?.preview ?? page;
  const places = displayGrid(gridOf(shownPage, deviceClass, sizeOf), ignored);
  const instances = new Map(page.widgets.map((widget) => [widget.id, widget]));
  const paired = deviceClass === 'phone' && !editing;
  const placed: readonly PairedPlace[] = paired
    ? pairSmall(places, (id) => registry.get(instances.get(id)?.type ?? '')?.small === true)
    : places.map((place) => ({ ...place, half: null }));
  // While a pointer drags, the boxes keep their order in the document: a handle that is moved in it loses the pointer, and the drop.
  const heldOrder = gesture?.via === 'pointer' ? gridOf(gesture.origin, deviceClass, sizeOf).map((place) => place.id) : null;
  const drawn = heldOrder === null ? placed : [...placed].sort((a, b) => heldOrder.indexOf(a.id) - heldOrder.indexOf(b.id));
  const rows = drawn.reduce((bottom, place) => Math.max(bottom, place.y + place.h), 0);
  // The first widgets of the page, while they are of the types that stand above the bar and none stands beside them.
  const top = editing ? [] : style.chrome?.top ?? [];
  const isTop = (place: PairedPlace) => top.includes(instances.get(place.id)?.type ?? '');
  const firstBelow = drawn.reduce((y, place) => (isTop(place) ? y : Math.min(y, place.y)), rows);
  const above = drawn.filter((place) => isTop(place) && place.y + place.h <= firstBelow);
  const below = drawn.filter((place) => !above.includes(place));
  const skipped = above.reduce((bottom, place) => Math.max(bottom, place.y + place.h), 0);

  function titleOf(id: string): string {
    const type = instances.get(id)?.type ?? '';
    return titleFor(registry.get(type), instances.get(id)?.options);
  }

  function titleFor(definition: WidgetDefinition<never> | undefined, options: WidgetOptions | undefined): string {
    if (definition === undefined) return '';
    const key = definition.instanceTitle?.(options ?? {}, look) ?? null;
    if (key === null) return t(definition.titleKey);
    return has(key) ? t(key) : (definition.instanceName?.(options ?? {}) ?? t(definition.titleKey));
  }

  const announce = useCallback((text: string) => {
    setAnnouncement((previous) => (previous === text ? `${text}\u200b` : text));
  }, []);

  // ---- session ----

  const dirty = session !== null && isDirty(session);

  function startEditing() {
    setSession(beginSession(live));
    setSaved(false);
  }

  function edit(change: (current: PageLayout) => PageLayout) {
    setSession((current) =>
      current === null ? current : applyEdit(current, withPage(current.draft, pageId, change(current.draft.pages[pageId] ?? page))),
    );
  }

  function replaceLayout(next: DashboardLayout) {
    setSession((current) => (current === null ? current : applyEdit(current, next)));
  }

  async function finish() {
    if (session === null) return;
    setSaving(true);
    try {
      await store.save(toStored(style, registry, session.draft, store.stationPreset));
      setSession(null);
      setSaved(true);
      announce(t('widgets.announce.saved'));
    } finally {
      setSaving(false);
    }
  }

  function cancel() {
    if (dirty) setConfirmation({ kind: 'discard' });
    else setSession(null);
  }

  function confirm(action: Confirmation) {
    setConfirmation(null);
    switch (action.kind) {
      case 'discard':
        setSession(null);
        break;
      case 'preset':
        replaceLayout({ preset: action.preset, pages: materialize(style, registry, { preset: action.preset, pages: {} }, action.preset).pages });
        announce(t('widgets.announce.presetApplied', { preset: t(`widgets.presets.${action.preset}`) }));
        break;
      case 'reset':
        replaceLayout({ pages: materialize(style, registry, undefined, store.stationPreset).pages });
        announce(t('widgets.announce.resetDone'));
        break;
      case 'device':
        if (deviceClass !== 'pc') edit((current) => followPc(current, deviceClass));
        announce(t('widgets.announce.resetDone'));
        break;
    }
  }

  // ---- gestures ----

  function setGestureBoth(next: Gesture | null) {
    gestureRef.current = next;
    setGesture(next);
  }

  function placeAnnouncement(id: string, kind: 'move' | 'resize', preview: PageLayout) {
    const place = displayGrid(gridOf(preview, deviceClass, sizeOf), ignored).find((candidate) => candidate.id === id);
    if (place === undefined) return;
    const title = titleOf(id);
    announce(
      kind === 'move'
        ? t('widgets.announce.moved', { title, column: place.x + 1, row: place.y + 1 })
        : t('widgets.announce.resized', { title, width: place.w, height: place.h }),
    );
  }

  function previewOf(origin: PageLayout, kind: 'move' | 'resize', id: string, a: number, b: number): PageLayout {
    return kind === 'move' ? movePlace(origin, deviceClass, context, id, a, b) : resizePlace(origin, deviceClass, context, id, a, b);
  }

  function beginGesture(id: string, kind: 'move' | 'resize', via: 'pointer' | 'keyboard', startX = 0, startY = 0): Gesture | null {
    const origin = session?.draft.pages[pageId];
    if (origin === undefined) return null;
    const from = gridOf(origin, deviceClass, sizeOf).find((place) => place.id === id);
    if (from === undefined) return null;
    const next: Gesture = { kind, id, origin, preview: origin, via, startX, startY, from };
    setGestureBoth(next);
    return next;
  }

  function commitGesture() {
    const current = gestureRef.current;
    if (current === null) return;
    setGestureBoth(null);
    setSession((state) => (state === null ? state : applyEdit(state, withPage(state.draft, pageId, current.preview))));
  }

  function cancelGesture(announceIt: boolean) {
    const current = gestureRef.current;
    if (current === null) return;
    setGestureBoth(null);
    if (announceIt) announce(t('widgets.announce.cancelled', { title: titleOf(current.id) }));
  }

  function geometry() {
    const element = gridRef.current;
    const box = element?.getBoundingClientRect();
    const width = box?.width ?? 0;
    const columns = COLUMNS[deviceClass];
    const cell = (width - metrics.gap * (columns - 1)) / columns;
    // The rows grow with their content: a step of the pointer is the mean height of a row as it is drawn.
    const height = box?.height ?? 0;
    return { strideX: cell + metrics.gap, strideY: rows > 0 && height > 0 ? (height + metrics.gap) / rows : metrics.row + metrics.gap };
  }

  function onPointerDown(event: PointerEvent<HTMLElement>, id: string, kind: 'move' | 'resize') {
    if (event.pointerType === 'mouse' && event.button !== 0) return;
    event.preventDefault();
    event.currentTarget.setPointerCapture(event.pointerId);
    beginGesture(id, kind, 'pointer', event.clientX, event.clientY);
  }

  function onPointerMove(event: PointerEvent<HTMLElement>) {
    const current = gestureRef.current;
    if (current?.via !== 'pointer') return;
    const { strideX, strideY } = geometry();
    if (strideX <= 0) return;
    const dx = Math.round((event.clientX - current.startX) / strideX);
    const dy = Math.round((event.clientY - current.startY) / strideY);
    const preview =
      current.kind === 'move'
        ? previewOf(current.origin, 'move', current.id, current.from.x + dx, current.from.y + dy)
        : previewOf(current.origin, 'resize', current.id, current.from.w + dx, current.from.h + dy);
    setGestureBoth({ ...current, preview });
    // Near the top or bottom edge of the screen the page follows the finger.
    if (event.clientY < 80) window.scrollBy(0, -16);
    else if (event.clientY > window.innerHeight - 80) window.scrollBy(0, 16);
  }

  function onPointerEnd(event: PointerEvent<HTMLElement>, cancelled: boolean) {
    if (gestureRef.current?.via !== 'pointer') return;
    if (event.currentTarget.hasPointerCapture(event.pointerId)) event.currentTarget.releasePointerCapture(event.pointerId);
    if (cancelled) cancelGesture(false);
    else {
      const current = gestureRef.current;
      commitGesture();
      placeAnnouncement(current.id, current.kind, current.preview);
    }
  }

  function onKeyDown(event: KeyboardEvent<HTMLElement>, id: string, kind: 'move' | 'resize') {
    const arrow = ARROWS[event.key];
    if (arrow !== undefined) {
      event.preventDefault();
      let current = gestureRef.current;
      if (current?.id !== id || current.kind !== kind) current = beginGesture(id, kind, 'keyboard');
      if (current === null) return;
      const now = gridOf(current.preview, deviceClass, sizeOf).find((place) => place.id === id) ?? current.from;
      const preview =
        kind === 'move'
          ? previewOf(current.origin, 'move', id, now.x + arrow[0], now.y + arrow[1])
          : previewOf(current.origin, 'resize', id, now.w + arrow[0], now.h + arrow[1]);
      setGestureBoth({ ...current, preview });
      placeAnnouncement(id, kind, preview);
    } else if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault();
      commitGesture();
    } else if (event.key === 'Escape' && gestureRef.current !== null) {
      event.preventDefault();
      event.stopPropagation();
      cancelGesture(true);
    }
  }

  function onBlur() {
    // Leaving the handle with a key move in progress keeps the change (it can be undone).
    if (gestureRef.current?.via === 'keyboard') commitGesture();
  }

  // ---- other edits ----

  function order(id: string, delta: number) {
    const next = orderPlace(page, deviceClass, context, id, delta);
    edit((current) => orderPlace(current, deviceClass, context, id, delta));
    const index = displayGrid(gridOf(next, deviceClass, sizeOf), ignored).findIndex((place) => place.id === id);
    announce(t('widgets.announce.ordered', { title: titleOf(id), position: index + 1, total: places.length }));
  }

  function hide(id: string) {
    edit((current) => hidePlace(current, deviceClass, context, id));
    announce(t('widgets.announce.hidden', { title: titleOf(id) }));
    focusAfter.current = '@add';
  }

  function remove(id: string) {
    const title = titleOf(id);
    edit((current) => removeInstance(current, id));
    announce(t('widgets.announce.removed', { title }));
    focusAfter.current = '@add';
  }

  function show(id: string) {
    edit((current) => showPlace(current, deviceClass, context, id));
    announce(t('widgets.announce.shown', { title: titleOf(id) }));
    focusAfter.current = id;
    setPicker(false);
  }

  function add(type: string) {
    const definition = registry.get(type);
    if (definition === undefined) return;
    const id = nextInstanceId(page);
    const instance = { id, type, version: definition.version, options: defaultOptions(definition) };
    const withInstance = { ...page, widgets: [...page.widgets, instance] };
    const types = new Map(withInstance.widgets.map((widget) => [widget.id, widget.type]));
    const sizes: SizeOfInstance = (target, cls) => (registry.get(types.get(target) ?? '')?.sizes ?? UNKNOWN_SIZE)[cls];
    edit((current) => addInstance(current, instance, sizes));
    announce(t('widgets.announce.added', { title: t(definition.titleKey) }));
    focusAfter.current = id;
    setPicker(false);
  }

  /** Pinning from a widget saves the layout at once (edit mode has its own draft and its own Done). */
  const pinnedSeries = useMemo(
    () => new Set(page.widgets.filter((widget) => widget.type === 'number-card').map((widget) => String(widget.options?.['series'] ?? ''))),
    [page.widgets],
  );
  // Two saves in the same turn (a click on a legend, then another) each start from what the one before saved.
  const latest = useRef(live);
  useEffect(() => {
    latest.current = live;
  }, [live]);
  const pageActions = useMemo<PageActions>(() => {
    async function saveWith(change: (current: PageLayout) => PageLayout) {
      const base = latest.current;
      const next = withPage(base, pageId, change(base.pages[pageId] ?? page));
      latest.current = next;
      await store.save(toStored(style, registry, next, store.stationPreset));
    }
    /** The range and the comparison belong to the dashboard: a style with several pages keeps them the same on all. */
    async function saveSettings(patch: PageSettings) {
      let next = latest.current;
      for (const { id } of style.pages) {
        const current = next.pages[id];
        if (current !== undefined) next = withPage(next, id, { ...current, settings: { ...(current.settings ?? {}), ...patch } });
      }
      latest.current = next;
      await store.save(toStored(style, registry, next, store.stationPreset));
    }
    return {
      saveOptions: (id, patch) => {
        void saveWith((current) => {
          const found = current.widgets.find((widget) => widget.id === id);
          return found === undefined ? current : setOptions(current, id, { ...(found.options ?? {}), ...patch });
        });
      },
      setRange: (range) => {
        void saveSettings({ range });
      },
      setCompare: (compare) => {
        void saveSettings({ compare });
      },
      pinnedSeries,
      pinSeries: (series) => {
        const definition = registry.get('number-card');
        if (definition === undefined || pinnedSeries.has(series)) return;
        void saveWith((current) => {
          const instance = {
            id: nextInstanceId(current),
            type: 'number-card',
            version: definition.version,
            options: { ...defaultOptions(definition), series },
          };
          const sizes: SizeOfInstance = (target, cls) => (target === instance.id ? definition.sizes[cls] : (registry.get(current.widgets.find((widget) => widget.id === target)?.type ?? '')?.sizes ?? UNKNOWN_SIZE)[cls]);
          return addInstance(current, instance, sizes);
        });
      },
      unpinSeries: (series) => {
        const found = page.widgets.find((widget) => widget.type === 'number-card' && widget.options?.['series'] === series);
        if (found !== undefined) void saveWith((current) => removeInstance(current, found.id));
      },
    };
  }, [page, pageId, pinnedSeries, registry, store, style]);

  // What the search of the menu asks of the page.
  usePageCommand('edit', () => {
    if (session === null) startEditing();
  });
  usePageCommand('picker', () => {
    if (session === null) startEditing();
    setPicker(true);
  });
  usePageCommand('range', ({ range }) => {
    if (session !== null) return;
    pageActions.setRange(range);
    onRange?.();
  });

  useEffect(() => {
    const target = focusAfter.current;
    if (target === null) return;
    focusAfter.current = null;
    if (target === '@add') addRef.current?.focus();
    else gridRef.current?.querySelector<HTMLElement>(`[data-handle="${target}"]`)?.focus();
  });

  // ---- rendering ----

  // Hidden on this screen size, plus what this version does not know (kept, never drawn, offered for removal).
  const hiddenIds = new Set(hiddenOn(page, deviceClass, sizeOf).map((instance) => instance.id));
  const hidden: HiddenInstance[] = page.widgets
    .filter((instance) => {
      const visibility = visibilities.get(instance.id) ?? 'unknown';
      return visibility === 'unknown' || (hiddenIds.has(instance.id) && isDrawn(visibility));
    })
    .map((instance) => ({ instance, definition: registry.get(instance.type) }));
  const present = new Set(page.widgets.map((widget) => widget.type));

  const optionsInstance = optionsFor === null ? undefined : instances.get(optionsFor);
  const optionsDefinition = optionsInstance === undefined ? undefined : registry.get(optionsInstance.type);

  function actionsFor(id: string): FrameActions {
    return {
      onPointerDown: (event, kind) => {
        onPointerDown(event, id, kind);
      },
      onPointerMove,
      onPointerEnd,
      onKeyDown: (event, kind) => {
        onKeyDown(event, id, kind);
      },
      onBlur,
      onOrder: (delta) => {
        order(id, delta);
      },
      onOptions: () => {
        setOptionsFor(id);
      },
      onHide: () => {
        hide(id);
      },
      onRemove: () => {
        remove(id);
      },
    };
  }

  const showsStatus = saved || ['pending', 'offline', 'rejected'].includes(store.status);
  const statusText =
    store.status === 'pending' || saving
      ? t('widgets.status.saving')
      : store.status === 'synced'
        ? t('widgets.status.saved')
        : store.status === 'offline'
          ? t('widgets.status.offline')
          : store.status === 'rejected'
            ? t('widgets.status.rejected')
            : t('widgets.status.local');

  const gridStyle = {
    gridTemplateColumns: `repeat(${String(paired ? 2 : COLUMNS[deviceClass])}, minmax(0, 1fr))`,
    gridAutoRows: `minmax(${String(metrics.row)}px, auto)`,
    gap: `${String(metrics.gap)}px`,
  };

  const analytics = look === 'analytics';
  const mission = look === 'mission';
  const tabs = style.pages.length > 1 && (
    <Tabs
      label={t('widgets.page.tabs')}
      idPrefix={pagesId}
      items={style.pages.map((entry) => ({ id: entry.id, label: t(entry.titleKey) }))}
      selected={pageId}
      onSelect={setPageId}
    />
  );

  const editButton = !editing && (
    <Button className="widgets-edit" onClick={startEditing} {...(analytics && deviceClass === 'phone' ? { 'aria-label': t('widgets.edit.start') } : {})}>
      <Icon icon={EditIcon} />
      {t(analytics && deviceClass === 'phone' ? 'widgets.edit.short' : 'widgets.edit.start')}
    </Button>
  );
  const status = showsStatus && !editing && (
    <Badge tone={store.status === 'synced' ? 'success' : store.status === 'pending' ? 'info' : 'attention'} role="status">
      {statusText}
    </Badge>
  );

  function drawPlace(place: PairedPlace, up: number) {
    const instance = instances.get(place.id);
    if (instance === undefined) return null;
    const definition = registry.get(instance.type);
    if (definition === undefined) return null;
    const visibility = visibilities.get(place.id) ?? 'unknown';
    const deviceOptions = instance.options ?? {};
    return (
      <WidgetFrame
        key={place.id}
        id={place.id}
        type={instance.type}
        title={titleFor(definition, instance.options)}
        place={{ ...place, y: place.y - up, ...(paired ? { x: place.half === 2 ? 1 : 0, w: place.half === null ? 2 : 1 } : {}) }}
        frame={definition.frame ?? 'titled'}
        editing={editing}
        active={gesture?.id === place.id}
        hintId={hintId}
        actions={editing ? actionsFor(place.id) : null}
      >
        <WidgetBody
          definition={definition}
          visibility={visibility}
          props={{ id: place.id, options: deviceOptions as never, deviceClass: deviceClass satisfies DeviceClass, editing }}
        />
      </WidgetFrame>
    );
  }
  const around = (children: ReactNode) => (
    <DashboardLookContext.Provider value={look}>
      <PageSettingsContext.Provider value={page.settings ?? NO_SETTINGS}>
        <PageActionsContext.Provider value={editing ? null : pageActions}>{children}</PageActionsContext.Provider>
      </PageSettingsContext.Provider>
    </DashboardLookContext.Provider>
  );

  function openWidget(targetPage: string, widgetId: string) {
    if (gestureRef.current !== null) return;
    if (style.pages.some((entry) => entry.id === targetPage)) setPageId(targetPage);
    setShown({ id: widgetId });
  }

  return (
    <div className={`widgets ${deviceClass}${editing ? ' is-editing' : ''}`} data-device={deviceClass} data-density={density}>
      {editing && inDataRouter && dirty && <NavigationGuard />}
      {header?.(openWidget)}
      {mission && (
        <div className="mission-head">
          {lead}
          {status}
          {editButton}
        </div>
      )}
      {above.length > 0 &&
        around(
          <div className="widget-grid widget-top" style={{ ...gridStyle, gap: 0, gridAutoRows: 'auto' }}>
            {above.map((place) => drawPlace(place, 0))}
          </div>,
        )}
      <div className={cx('widgets-toolbar', style.chrome?.story === true && 'widgets-bar', analytics && 'widgets-tabbar', mission && 'mission-bar', look === 'chain' && 'chain-bar', editing && 'editing')} hidden={mission && editing}>
        {!mission && lead}
        {analytics && tabs}
        {!editing && style.chrome?.range === true && (
          <div className="hchart-ranges page-range" role="group" aria-label={t('widgets.range.label')}>
            {HISTORY_RANGES.map((value) => (
              <button
                key={value}
                type="button"
                className="hchart-range"
                aria-pressed={(page.settings?.range ?? DEFAULT_PAGE_RANGE) === value}
                onClick={() => {
                  pageActions.setRange(value);
                  onRange?.();
                }}
              >
                {t(RANGE_LABELS[value])}
              </button>
            ))}
          </div>
        )}
        {!editing && (typeof controls === 'function' ? <Controls draw={controls} settings={page.settings ?? NO_SETTINGS} actions={pageActions} /> : controls)}
        {!mission && editButton}
        {!editing && tail}
        {!mission && status}
      </div>
      {session !== null && (
          <div className="widgets-editbar">
            <p className="widgets-mode">{t('widgets.edit.mode', { device: t(`widgets.device.${deviceClass}`) })}</p>
            <div className="widgets-toolbar-actions">
              <Button
                ref={addRef}
                onClick={() => {
                  setPicker(true);
                }}
              >
                <Icon icon={Plus} />
                {t('widgets.edit.add')}
              </Button>
              <Button
                disabled={session.past.length === 0}
                onClick={() => {
                  setSession(undo(session));
                  announce(t('widgets.announce.undone'));
                }}
              >
                <Icon icon={Undo2} />
                {t('widgets.edit.undo')}
              </Button>
              <Button
                disabled={session.future.length === 0}
                onClick={() => {
                  setSession(redo(session));
                  announce(t('widgets.announce.redone'));
                }}
              >
                <Icon icon={Redo2} />
                {t('widgets.edit.redo')}
              </Button>
              <Button
                onClick={() => {
                  setConfirmation({ kind: 'reset' });
                }}
              >
                <Icon icon={RotateCcw} />
                {t('widgets.edit.reset')}
              </Button>
              {deviceClass !== 'pc' && hasOwnGrid(page, deviceClass) && (
                <Button
                  onClick={() => {
                    setConfirmation({ kind: 'device' });
                  }}
                >
                  {t('widgets.edit.resetDevice')}
                </Button>
              )}
              <Button onClick={cancel}>{t('widgets.edit.cancel')}</Button>
              <Button
                variant="primary"
                disabled={saving}
                onClick={() => {
                  void finish();
                }}
              >
                {t('widgets.edit.done')}
              </Button>
            </div>
          </div>
      )}
      {!editing && (typeof note === 'function' ? note(page.settings ?? NO_SETTINGS) : note)}
      {store.conflict && (
        <Alert tone="attention" title={t('widgets.status.conflictTitle')}>
          <p>{t('widgets.status.conflictText')}</p>
          <div className="form-actions">
            <Button
              onClick={() => {
                void store.resolveConflict('mine');
              }}
            >
              {t('widgets.status.keepMine')}
            </Button>
            <Button
              onClick={() => {
                void store.resolveConflict('theirs');
              }}
            >
              {t('widgets.status.useOther')}
            </Button>
          </div>
        </Alert>
      )}
      {editing && (
        <>
          <p className="field-help">{deviceClass === 'phone' ? t('widgets.edit.phoneNote') : t('widgets.edit.hint')}</p>
          <p id={hintId} className="visually-hidden">
            {t('widgets.edit.hint')}
          </p>
          <p id={`${hintId}-resize`} className="visually-hidden">
            {t('widgets.edit.resizeHint')}
          </p>
        </>
      )}
      {!analytics && tabs}
      {around(
      <div
        ref={gridRef}
        className="widget-grid"
        style={gridStyle}
        data-rows={rows - skipped}
        {...(style.pages.length > 1
          ? { role: 'tabpanel', id: `${pagesId}-panel-${pageId}`, 'aria-labelledby': `${pagesId}-tab-${pageId}` }
          : {})}
      >
        {below.map((place) => drawPlace(place, skipped))}
      </div>,
      )}
      <div role="status" aria-live="polite" className="visually-hidden widgets-live">
        {announcement}
      </div>
      {picker && (
        <Picker
          style={style}
          registry={registry}
          environment={environment}
          present={present}
          hidden={hidden}
          onAdd={add}
          onShow={show}
          onRemove={(id) => {
            remove(id);
          }}
          onPreset={(preset) => {
            setPicker(false);
            setConfirmation({ kind: 'preset', preset });
          }}
          onClose={() => {
            setPicker(false);
          }}
        />
      )}
      {optionsInstance !== undefined && optionsDefinition !== undefined && (
        <OptionsDialog
          title={t(optionsDefinition.titleKey)}
          definition={optionsDefinition}
          options={optionsInstance.options ?? {}}
          onApply={(options) => {
            edit((current) => setOptions(current, optionsInstance.id, options));
            setOptionsFor(null);
          }}
          onClose={() => {
            setOptionsFor(null);
          }}
        />
      )}
      <ConfirmDialog
        open={confirmation !== null}
        title={confirmationTitle(confirmation, t)}
        message={confirmationText(confirmation, t)}
        confirmLabel={confirmation?.kind === 'discard' ? t('widgets.discard.discard') : confirmation?.kind === 'preset' ? t('widgets.presets.apply') : t('widgets.reset.confirm')}
        cancelLabel={confirmation?.kind === 'discard' ? t('widgets.discard.keep') : t('common.cancel')}
        closeLabel={t('common.close')}
        tone="neutral"
        onConfirm={() => {
          if (confirmation !== null) confirm(confirmation);
        }}
        onCancel={() => {
          setConfirmation(null);
        }}
      />
    </div>
  );
}

type Translate = ReturnType<typeof useI18n>['t'];

function confirmationTitle(confirmation: Confirmation | null, t: Translate): string {
  switch (confirmation?.kind) {
    case 'preset':
      return t('widgets.presets.confirmTitle', { preset: t(`widgets.presets.${confirmation.preset}`) });
    case 'reset':
      return t('widgets.reset.confirmTitle');
    case 'device':
      return t('widgets.reset.deviceTitle');
    case 'discard':
      return t('widgets.discard.title');
    case undefined:
      return '';
  }
}

function confirmationText(confirmation: Confirmation | null, t: Translate): string {
  switch (confirmation?.kind) {
    case 'preset':
      return t('widgets.presets.confirmText');
    case 'reset':
      return t('widgets.reset.confirmText');
    case 'device':
      return t('widgets.reset.deviceText');
    case 'discard':
      return t('widgets.discard.text');
    case undefined:
      return '';
  }
}

