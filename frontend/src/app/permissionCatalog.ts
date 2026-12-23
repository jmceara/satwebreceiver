// SPDX-License-Identifier: GPL-3.0-or-later

/**
 * The permission catalog of the server (`docs/security/authorization.md#permissions`), in catalog
 * order. The server is the authority: this list only types the names the interface checks.
 */
export const PERMISSIONS = [
  'dashboard.view',
  'sdr.view',
  'sdr.control',
  'spectrum.view',
  'spectrum.control',
  'antenna.view',
  'antenna.manage',
  'satellites.view',
  'satellites.manage',
  'plugins.view',
  'pipelines.view',
  'pipelines.control',
  'images.view',
  'images.process',
  'images.export',
  'receptions.view',
  'monitor.view',
  'alerts.view',
  'alerts.acknowledge',
  'alerts.manage',
  'logs.view',
  'logs.security',
  'config.view',
  'config.change',
  'system.restart',
  'storage.manage',
  'retention.run',
  'backup.manage',
  'administration.view',
  'users.manage',
] as const;

export type Permission = (typeof PERMISSIONS)[number];
