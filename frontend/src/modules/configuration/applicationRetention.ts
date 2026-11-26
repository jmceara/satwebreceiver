// SPDX-License-Identifier: GPL-3.0-or-later

import { api as applicationApi } from '../../api';
import { retentionApi } from '../../api/retention';

/**
 * The retention resources of the application, one instance for the application: a new one at each
 * render would reload the retention screens forever.
 */
export const APPLICATION_RETENTION = retentionApi(applicationApi);
