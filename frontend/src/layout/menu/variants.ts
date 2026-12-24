// SPDX-License-Identifier: GPL-3.0-or-later

import type { LucideIcon } from 'lucide-react';

import { MODULES, type ModuleEntry } from '../../app/modules';
import {
  AnimationIcon,
  AntennaIcon,
  BellIcon,
  FlowIcon,
  GridIcon,
  GuideIcon,
  HealthIcon,
  HomeIcon,
  LogIcon,
  PastIcon,
  PictureIcon,
  QualityIcon,
  ReceiverIcon,
  RulesIcon,
  SatelliteIcon,
  SettingsIcon,
  SignalIcon,
  StorageIcon,
  SupportIcon,
  TextIcon,
  UsersIcon,
} from '../../components/stationIcons';
import type { TranslationKey } from '../../i18n/catalog';
import type { InterfaceMode } from '../../shared/interfaceMode/interfaceMode';
import { shownIn } from '../../shared/interfaceMode/interfaceMode';
import type { ModuleId } from '../../shared/interfaceMode/registry';
import type { MenuVariant } from '../../shared/preferences';

/**
 * The menu variants (ADR-044 decision 6): data over the one module registry. A variant says where each module stands, never whether
 * it exists: the permission and the mode of the registry apply before it.
 */
export type NewMenuVariant = Exclude<MenuVariant, 'classic'>;
export type MenuAccent = 'info' | 'success' | 'attention' | 'identity' | 'muted';

export interface MenuGroup {
  readonly id: string;
  readonly labelKey: TranslationKey;
  readonly accent: MenuAccent;
  /** Icon of the group on the narrow rail. */
  readonly icon: LucideIcon;
}

export interface MenuVariantDefinition<G extends string = string> {
  readonly id: NewMenuVariant;
  readonly groups: readonly (MenuGroup & { readonly id: G })[];
  /** The group of every module, in the order of the menu: a new module without a place is a type error. */
  readonly placement: Readonly<Record<ModuleId, G | 'top'>>;
  readonly defaultPins: readonly ModuleId[];
  readonly defaultOpen: readonly string[];
  /** The bar of the phone, before the person chooses pins; an item the person may not see is replaced by the next one. */
  readonly tabs: readonly ModuleId[];
  readonly sections: {
    readonly search: 'side' | 'top';
    readonly mode: 'side' | 'top' | 'account';
    readonly recent: boolean;
  };
}

const group = <G extends string>(id: G, labelKey: TranslationKey, accent: MenuAccent, icon: LucideIcon) => ({ id, labelKey, accent, icon });
const define = <G extends string>(definition: MenuVariantDefinition<G>): MenuVariantDefinition => definition;

export const MENU_VARIANT_DATA: Readonly<Record<NewMenuVariant, MenuVariantDefinition>> = {
  story: define({
    id: 'story',
    groups: [
      group('images', 'menu.groups.images', 'info', PictureIcon),
      group('reception', 'menu.groups.reception', 'success', AntennaIcon),
      group('history', 'menu.groups.history', 'attention', PastIcon),
      group('station', 'menu.groups.station', 'identity', HealthIcon),
      group('setup', 'menu.groups.setup', 'muted', SettingsIcon),
    ],
    placement: {
      dashboard: 'top',
      'latest-images': 'images',
      'image-gallery': 'images',
      'image-animation': 'images',
      'product-catalog': 'images',
      'image-viewer': 'images',
      'image-comparison': 'images',
      'image-enhancement': 'images',
      'antenna-alignment': 'reception',
      'sdr-manager': 'reception',
      'spectrum-analyzer': 'reception',
      'satellite-manager': 'reception',
      'pipeline-manager': 'reception',
      'reception-quality': 'history',
      'reception-history': 'history',
      'text-search': 'history',
      alerts: 'station',
      'system-monitor': 'station',
      logs: 'station',
      configuration: 'setup',
      administration: 'setup',
      'enhanced-product-rules': 'setup',
      'retention-policies': 'setup',
      'plugin-manager': 'setup',
    },
    defaultPins: ['latest-images', 'image-gallery'],
    defaultOpen: ['images', 'reception', 'station'],
    tabs: ['latest-images', 'image-gallery', 'antenna-alignment'],
    sections: { search: 'side', mode: 'side', recent: true },
  }),
  analytics: define({
    id: 'analytics',
    groups: [
      group('receive', 'menu.groups.receive', 'success', AntennaIcon),
      group('products', 'menu.groups.products', 'info', PictureIcon),
      group('analyse', 'menu.groups.analyse', 'attention', QualityIcon),
      group('station-setup', 'menu.groups.stationSetup', 'muted', SettingsIcon),
    ],
    placement: {
      dashboard: 'top',
      'latest-images': 'top',
      alerts: 'top',
      'pipeline-manager': 'receive',
      'sdr-manager': 'receive',
      'spectrum-analyzer': 'receive',
      'antenna-alignment': 'receive',
      'satellite-manager': 'receive',
      'image-gallery': 'products',
      'image-animation': 'products',
      'product-catalog': 'products',
      'enhanced-product-rules': 'products',
      'text-search': 'products',
      'image-viewer': 'products',
      'image-comparison': 'products',
      'image-enhancement': 'products',
      'reception-quality': 'analyse',
      'reception-history': 'analyse',
      'system-monitor': 'analyse',
      logs: 'analyse',
      configuration: 'station-setup',
      administration: 'station-setup',
      'retention-policies': 'station-setup',
      'plugin-manager': 'station-setup',
    },
    defaultPins: ['latest-images', 'reception-quality'],
    defaultOpen: ['receive', 'products'],
    tabs: ['latest-images', 'antenna-alignment', 'alerts'],
    sections: { search: 'side', mode: 'account', recent: false },
  }),
  mission: define({
    id: 'mission',
    groups: [
      group('images', 'menu.groups.images', 'info', PictureIcon),
      group('receive', 'menu.groups.receive', 'success', AntennaIcon),
      group('analyse', 'menu.groups.analyse', 'attention', QualityIcon),
      group('station', 'menu.groups.station', 'identity', SettingsIcon),
    ],
    placement: {
      dashboard: 'top',
      alerts: 'top',
      'latest-images': 'images',
      'image-gallery': 'images',
      'image-animation': 'images',
      'product-catalog': 'images',
      'enhanced-product-rules': 'images',
      'image-viewer': 'images',
      'image-comparison': 'images',
      'image-enhancement': 'images',
      'antenna-alignment': 'receive',
      'spectrum-analyzer': 'receive',
      'sdr-manager': 'receive',
      'satellite-manager': 'receive',
      'pipeline-manager': 'receive',
      'reception-history': 'analyse',
      'reception-quality': 'analyse',
      'text-search': 'analyse',
      'system-monitor': 'analyse',
      logs: 'analyse',
      configuration: 'station',
      'retention-policies': 'station',
      'plugin-manager': 'station',
      administration: 'station',
    },
    defaultPins: ['latest-images', 'spectrum-analyzer'],
    defaultOpen: ['images', 'receive'],
    tabs: ['latest-images', 'antenna-alignment', 'alerts'],
    sections: { search: 'top', mode: 'top', recent: false },
  }),
  signal: define({
    id: 'signal',
    groups: [
      group('signal', 'menu.groups.signal', 'success', SignalIcon),
      group('images-and-text', 'menu.groups.imagesAndText', 'info', PictureIcon),
      group('reception-setup', 'menu.groups.receptionSetup', 'attention', ReceiverIcon),
      group('station', 'menu.groups.station', 'identity', HealthIcon),
    ],
    placement: {
      dashboard: 'top',
      'spectrum-analyzer': 'signal',
      'antenna-alignment': 'signal',
      'reception-quality': 'signal',
      'reception-history': 'signal',
      'latest-images': 'images-and-text',
      'image-gallery': 'images-and-text',
      'image-animation': 'images-and-text',
      'text-search': 'images-and-text',
      'product-catalog': 'images-and-text',
      'image-viewer': 'images-and-text',
      'image-comparison': 'images-and-text',
      'image-enhancement': 'images-and-text',
      'sdr-manager': 'reception-setup',
      'satellite-manager': 'reception-setup',
      'pipeline-manager': 'reception-setup',
      'plugin-manager': 'reception-setup',
      'enhanced-product-rules': 'reception-setup',
      'retention-policies': 'reception-setup',
      alerts: 'station',
      'system-monitor': 'station',
      logs: 'station',
      configuration: 'station',
      administration: 'station',
    },
    defaultPins: ['latest-images', 'spectrum-analyzer', 'antenna-alignment'],
    defaultOpen: [],
    tabs: ['latest-images', 'reception-quality', 'antenna-alignment', 'alerts'],
    sections: { search: 'side', mode: 'side', recent: true },
  }),
};

/** The icons of the new variants, as drawn in the mockups; the classic menu keeps the ones of the registry. */
const ICONS: Readonly<Partial<Record<ModuleId, LucideIcon>>> = {
  dashboard: HomeIcon,
  'latest-images': PictureIcon,
  'image-gallery': GridIcon,
  'image-animation': AnimationIcon,
  'product-catalog': GuideIcon,
  'antenna-alignment': AntennaIcon,
  'sdr-manager': ReceiverIcon,
  'spectrum-analyzer': SignalIcon,
  'satellite-manager': SatelliteIcon,
  'pipeline-manager': FlowIcon,
  'reception-quality': QualityIcon,
  'reception-history': PastIcon,
  'text-search': TextIcon,
  alerts: BellIcon,
  'system-monitor': HealthIcon,
  logs: LogIcon,
  configuration: SettingsIcon,
  administration: UsersIcon,
  'enhanced-product-rules': RulesIcon,
  'retention-policies': StorageIcon,
  'plugin-manager': SupportIcon,
};

/** The short name of a module in the new menus. The title of its page keeps the module name (ADR-044). */
export function menuLabelKey(module: Pick<ModuleEntry, 'labelKey'>): TranslationKey {
  return module.labelKey.replace(/^modules\./, 'menu.labels.') as TranslationKey;
}

/** A module as a variant draws it. */
export interface MenuItem {
  readonly module: ModuleEntry;
  readonly id: ModuleId;
  readonly path: string;
  readonly labelKey: TranslationKey;
  readonly icon: LucideIcon;
  readonly accent: MenuAccent;
  /** `null` for the items above the groups. */
  readonly group: MenuGroup | null;
  readonly advanced: boolean;
}

/** Every module the person may open that has a menu item, in the order of the variant; an advanced one is marked, not left out. */
export function itemsOf(variant: MenuVariantDefinition, granted: ReadonlySet<string>): readonly MenuItem[] {
  const byId = new Map(MODULES.map((module) => [module.id, module]));
  return (Object.keys(variant.placement) as ModuleId[]).flatMap((id) => {
    const module = byId.get(id);
    if (module?.inMenu !== true || (module.permission !== null && !granted.has(module.permission))) return [];
    const place = variant.groups.find((candidate) => candidate.id === variant.placement[id]) ?? null;
    return [
      {
        module,
        id,
        path: module.path,
        labelKey: menuLabelKey(module),
        icon: ICONS[id] ?? module.icon,
        accent: place?.accent ?? (id === 'alerts' ? 'identity' : 'info'),
        group: place,
        advanced: module.mode === 'advanced',
      },
    ];
  });
}

/** The items the menu shows in the mode; the page that is open stays listed even when it is an advanced one. */
export function shownItems(items: readonly MenuItem[], mode: InterfaceMode, current: ModuleId | null): readonly MenuItem[] {
  return items.filter((item) => shownIn(mode, item.module.mode) || item.id === current);
}

/**
 * The bar of the phone: the dashboard and three more. They are the first pins once the person chose pins, completed from the
 * variant, and always something the person may see.
 */
export function barItems(variant: MenuVariantDefinition, visible: readonly MenuItem[], ownPins: readonly string[] | null): readonly MenuItem[] {
  const byId = new Map(visible.map((item) => [item.id as string, item]));
  const wanted = [...(ownPins ?? []), ...variant.tabs, ...visible.map((item) => item.id)];
  const chosen: MenuItem[] = [];
  for (const id of wanted) {
    const item = byId.get(id);
    if (item !== undefined && item.id !== 'dashboard' && !chosen.includes(item)) chosen.push(item);
    if (chosen.length === 3) break;
  }
  const home = byId.get('dashboard');
  return home === undefined ? chosen : [home, ...chosen];
}

const SHORT: Readonly<Partial<Record<ModuleId, TranslationKey>>> = {
  'latest-images': 'menu.short.latestImages',
  'antenna-alignment': 'menu.short.antennaAlignment',
  'reception-quality': 'menu.short.receptionQuality',
};

/** The name on the bar of the phone, where one word fits. */
export function barLabelKey(item: MenuItem): TranslationKey {
  return SHORT[item.id] ?? item.labelKey;
}

/** The module of an address: `/sdr-manager/x/settings` belongs to the receivers. */
export function moduleAt(pathname: string): ModuleEntry | undefined {
  if (pathname === '/') return MODULES.find((module) => module.path === '/');
  const base = `/${pathname.split('/')[1] ?? ''}`;
  return MODULES.find((module) => module.path === base);
}

/** The item marked as current for a page without one of its own: the images it works on come from the gallery. */
export function menuModuleAt(pathname: string): ModuleId | null {
  const module = moduleAt(pathname);
  if (module === undefined) return null;
  return module.inMenu ? module.id : 'image-gallery';
}
