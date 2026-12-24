// SPDX-License-Identifier: GPL-3.0-or-later

import { MODULES } from '../../app/modules';
import type { Crumb } from '../pageMeta';
import { menuLabelKey, type MenuVariantDefinition } from './variants';

/**
 * The trail of the new menus: the names are the ones of the menu, and the group of the page stands after the dashboard. On a phone
 * only the two ends fit.
 */
export function menuCrumbs(crumbs: readonly Crumb[], variant: MenuVariantDefinition, phone: boolean): readonly Crumb[] {
  const moduleOf = (crumb: Crumb | undefined) => MODULES.find((module) => module.labelKey === crumb?.labelKey);
  const named = crumbs.map((crumb) => {
    const module = moduleOf(crumb);
    return module === undefined ? crumb : { ...crumb, labelKey: menuLabelKey(module) };
  });
  const [home, ...rest] = named;
  if (home === undefined || rest.length === 0) return named;
  if (phone) return [home, ...rest.slice(-1)];
  const module = moduleOf(crumbs[crumbs.length - 1]);
  const group = module === undefined ? undefined : variant.groups.find((entry) => entry.id === variant.placement[module.id]);
  return group === undefined ? named : [home, { labelKey: group.labelKey }, ...rest];
}
