// SPDX-License-Identifier: GPL-3.0-or-later

import type { TranslationKey } from '../../i18n/catalog';
import type { Permission } from '../../app/permissionCatalog';
import { createRegistry, sizesFor } from './registry';
import type {
  DashboardStyleDefinition,
  PageLayout,
  WidgetAvailability,
  WidgetDefinition,
  WidgetInstance,
  WidgetProps,
} from './types';

/** Test widgets and a test style for the engine: no data of the product. */

function Probe({ id, options, deviceClass }: WidgetProps) {
  return (
    <p data-testid={`probe-${id}`}>{['probe', id, deviceClass, String(options['label'] ?? '')].join(' ')}</p>
  );
}

function Broken(): never {
  throw new Error('a widget that fails');
}

export const TITLES = {
  probe: 'widgets.types.numberCard.title',
  broken: 'widgets.types.gauge.title',
  other: 'widgets.types.notices.title',
  advanced: 'widgets.types.spectrum.title',
  future: 'widgets.types.signalChain.title',
  secret: 'widgets.types.healthSummary.title',
} as const satisfies Record<string, TranslationKey>;

function definition(
  type: string,
  key: keyof typeof TITLES,
  extra: Partial<Omit<WidgetDefinition<never>, 'availability' | 'permission'>> & { availability?: WidgetAvailability; permission?: Permission | null } = {},
): WidgetDefinition<never> {
  const { availability = 'available', ...rest } = extra;
  return {
    type,
    version: 1,
    titleKey: TITLES[key],
    descriptionKey: 'widgets.types.numberCard.description',
    category: 'status',
    mode: 'simple',
    permission: null,
    sizes: sizesFor(4, 3, 2, 2),
    options: [{ kind: 'series', key: 'label', labelKey: 'widgets.options.series', default: 'none' }],
    sources: [],
    availability: () => availability,
    multiple: false,
    load: () => Promise.resolve({ default: Probe }),
    ...rest,
  };
}

export const TEST_REGISTRY = createRegistry([
  definition('probe', 'probe', { multiple: true }),
  definition('broken', 'broken', { load: () => Promise.resolve({ default: Broken as never }) }),
  definition('other', 'other', { multiple: true }),
  definition('advanced', 'advanced', { mode: 'advanced', sizes: sizesFor(6, 4, 3, 3) }),
  definition('future', 'future', { availability: 'notImplemented' }),
  definition('secret', 'secret', { permission: 'alerts.view' }),
]);

export const instance = (id: string, type: string, options: WidgetInstance['options'] = {}): WidgetInstance => ({ id, type, version: 1, options });

export function pageOf(...rows: readonly (readonly [WidgetInstance, number, number, number, number])[]): PageLayout {
  return {
    widgets: rows.map(([item]) => item),
    grids: { pc: rows.map(([item, x, y, w, h]) => ({ id: item.id, x, y, w, h })), tablet: null, phone: null },
  };
}

export const TEST_STYLE: DashboardStyleDefinition = {
  id: 'widgets-story',
  titleKey: 'preferences.dashboardStyle.value.widgets-story',
  pages: [{ id: 'main', titleKey: 'widgets.pages.main' }],
  defaultDensity: 'comfortable',
  presets: {
    owner: {
      main: pageOf([instance('a', 'probe', { label: 'a1' }), 0, 0, 6, 4], [instance('b', 'other'), 6, 0, 6, 4], [instance('c', 'probe', { label: 'c1' }), 0, 4, 12, 3]),
    },
    operator: { main: pageOf([instance('a', 'probe', { label: 'a1' }), 0, 0, 12, 4]) },
    minimal: { main: pageOf([instance('b', 'other'), 0, 0, 12, 4]) },
  },
};
