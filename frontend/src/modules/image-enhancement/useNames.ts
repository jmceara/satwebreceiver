// SPDX-License-Identifier: GPL-3.0-or-later

import type { ParameterDescriptor } from '../../api/enhancement';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';

/**
 * The names of the operations, their parameters and their choices come from the catalogs by identifier
 * (`imageEnhancement.operations.<id>.name`, `.parameters.<name>`, `.choices.<name>.<value>`). An identifier with no text
 * is shown as it is, so an operation a later task adds works before it is translated.
 */
export interface Names {
  readonly operation: (id: string) => string;
  readonly description: (id: string) => string | null;
  readonly parameter: (id: string, name: string) => string;
  readonly choice: (id: string, parameter: ParameterDescriptor, value: string) => string;
}

export function useNames(): Names {
  const { t, has } = useI18n();
  const base = (id: string) => `imageEnhancement.operations.${id}`;
  const text = (key: string, fallback: string) => (has(key) ? t(key as TranslationKey) : fallback);
  return {
    operation: (id) => text(`${base(id)}.name`, id),
    description: (id) => (has(`${base(id)}.description`) ? t(`${base(id)}.description` as TranslationKey) : null),
    parameter: (id, name) => text(`${base(id)}.parameters.${name}`, name),
    choice: (id, parameter, value) => {
      const label = text(`${base(id)}.choices.${parameter.name}.${value}`, value);
      return parameter.unit === '' ? label : `${label} ${parameter.unit}`;
    },
  };
}
