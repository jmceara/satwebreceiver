// SPDX-License-Identifier: GPL-3.0-or-later

import type { InterfaceMode } from '../../shared/interfaceMode';

/**
 * The mode of the reception setup of task 234 (ADR-023), now the interface mode of the whole
 * application (ADR-026, `shared/interfaceMode/`). Kept as an alias for compatibility.
 *
 * @deprecated Use `InterfaceMode` and `useInterfaceMode` from `shared/interfaceMode`.
 */
export type ReceptionMode = InterfaceMode;

/** The section that holds the simple setup (listed before the SDR section). */
export const RECEPTION_SECTION = 'reception';
