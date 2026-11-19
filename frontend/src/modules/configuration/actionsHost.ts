// SPDX-License-Identifier: GPL-3.0-or-later

import { createContext } from 'react';

/**
 * Where the Configuration page draws the Save bar of a section form: a bar at the end of the card,
 * after every panel of the section, that stays at the bottom of the window while the card is on
 * screen. `null` (no page around the form) draws the bar after the form.
 */
export const ActionsHostContext = createContext<HTMLElement | null>(null);
