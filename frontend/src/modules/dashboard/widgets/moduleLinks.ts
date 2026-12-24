// SPDX-License-Identifier: GPL-3.0-or-later

import { useMemo } from 'react';

import { MODULES, visibleModules } from '../../../app/modules';
import { usePermissions } from '../../../app/permissions';
import type { ModuleId } from '../../../shared/interfaceMode/registry';

/**
 * The address of a module the person may open; `null` without its permission. The mode does not matter here: an advanced screen opens
 * from a link in the Simple mode too, with its own notice.
 */
export function useModulePath(): (id: ModuleId) => string | null {
  const granted = usePermissions();
  return useMemo(() => {
    const paths = new Map(visibleModules(MODULES, granted, 'advanced').map((entry) => [entry.id, entry.path]));
    return (id) => paths.get(id) ?? null;
  }, [granted]);
}
