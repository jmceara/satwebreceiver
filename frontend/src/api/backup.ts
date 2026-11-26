// SPDX-License-Identifier: GPL-3.0-or-later

import type { ApiClient } from './client';

/** Who made a backup (task 030). */
export const BACKUP_KINDS = ['manual', 'automatic', 'safety'] as const;
export type BackupKind = (typeof BACKUP_KINDS)[number];

/** The operations run as jobs. */
export const BACKUP_JOBS = ['create', 'verify', 'restore', 'upload'] as const;
export type BackupJob = (typeof BACKUP_JOBS)[number];

/** Media type of a backup file. */
export const BACKUP_MEDIA_TYPE = 'application/vnd.satwebreceiver.backup';
/** Extension of a backup file. */
export const BACKUP_EXTENSION = '.swrbak';
/** Longest upload: the server's limit applies; this one is used for the upload's time limit. */
export const UPLOAD_TIMEOUT_MS = 600_000;

/** A stored backup. */
export interface BackupInfo {
  readonly id: string;
  readonly kind: BackupKind;
  readonly createdAt: string;
  readonly size: number;
}

/** What a verification found. */
export interface BackupVerified {
  readonly kind: BackupKind;
  readonly application: string;
  readonly createdAt: string;
  readonly databaseEngine: string;
  readonly configurationSchemaVersion: number;
  readonly databaseSchemaVersion: number;
  readonly configurationMigrated: boolean;
  readonly databaseMigrated: boolean;
  readonly tables: number;
  readonly records: number;
  readonly contentBytes: number;
}

/** What a restore did. */
export interface BackupRestored {
  readonly safetyBackup: string;
  readonly restartRequired: readonly string[];
  readonly records: number;
}

/** How the last job ended. */
export interface BackupJobReport {
  readonly kind: BackupJob;
  readonly source: string | null;
  readonly startedAt: string;
  readonly finishedAt: string;
  readonly ok: boolean;
  readonly error: { readonly code: string; readonly detail: string } | null;
  readonly created: BackupInfo | null;
  readonly verified: BackupVerified | null;
  readonly restored: BackupRestored | null;
}

/** `GET /api/v1/backups`. */
export interface BackupList {
  readonly backups: readonly BackupInfo[];
  readonly status: {
    readonly running: BackupJob | null;
    readonly queued: BackupJob | null;
    readonly postponed: boolean;
    readonly nextAutomatic: string | null;
    readonly last: BackupJobReport | null;
  };
  readonly schedule: { readonly intervalHours: number | null; readonly keep: number | null };
  readonly limits: { readonly maxUploadBytes: number };
}

type Json = Record<string, unknown>;

const isObject = (value: unknown): value is Json =>
  typeof value === 'object' && value !== null && !Array.isArray(value);
const isText = (value: unknown): value is string => typeof value === 'string';
const isTextOrNull = (value: unknown): value is string | null => value === null || isText(value);
const isCount = (value: unknown): value is number =>
  typeof value === 'number' && Number.isSafeInteger(value) && value >= 0;
const isCountOrNull = (value: unknown): value is number | null => value === null || isCount(value);
const isKind = (value: unknown): value is BackupKind => (BACKUP_KINDS as readonly unknown[]).includes(value);
const isJob = (value: unknown): value is BackupJob => (BACKUP_JOBS as readonly unknown[]).includes(value);
const isJobOrNull = (value: unknown): value is BackupJob | null => value === null || isJob(value);

export function isBackupInfo(value: unknown): value is BackupInfo {
  return (
    isObject(value) &&
    isText(value['id']) &&
    isKind(value['kind']) &&
    isText(value['createdAt']) &&
    isCount(value['size'])
  );
}

function isVerified(value: unknown): value is BackupVerified {
  return (
    isObject(value) &&
    isKind(value['kind']) &&
    isText(value['application']) &&
    isText(value['createdAt']) &&
    isText(value['databaseEngine']) &&
    isCount(value['configurationSchemaVersion']) &&
    isCount(value['databaseSchemaVersion']) &&
    typeof value['configurationMigrated'] === 'boolean' &&
    typeof value['databaseMigrated'] === 'boolean' &&
    isCount(value['tables']) &&
    isCount(value['records']) &&
    isCount(value['contentBytes'])
  );
}

function isRestored(value: unknown): value is BackupRestored {
  return (
    isObject(value) &&
    isText(value['safetyBackup']) &&
    Array.isArray(value['restartRequired']) &&
    value['restartRequired'].every(isText) &&
    isCount(value['records'])
  );
}

function isReport(value: unknown): value is BackupJobReport {
  const error = isObject(value) ? value['error'] : undefined;
  return (
    isObject(value) &&
    isJob(value['kind']) &&
    isTextOrNull(value['source']) &&
    isText(value['startedAt']) &&
    isText(value['finishedAt']) &&
    typeof value['ok'] === 'boolean' &&
    (error === null || (isObject(error) && isText(error['code']) && isText(error['detail']))) &&
    (value['created'] === null || isBackupInfo(value['created'])) &&
    (value['verified'] === null || isVerified(value['verified'])) &&
    (value['restored'] === null || isRestored(value['restored']))
  );
}

export function isBackupList(value: unknown): value is BackupList {
  if (!isObject(value)) return false;
  const status = value['status'];
  const schedule = value['schedule'];
  const limits = value['limits'];
  return (
    Array.isArray(value['backups']) &&
    value['backups'].every(isBackupInfo) &&
    isObject(status) &&
    isJobOrNull(status['running']) &&
    isJobOrNull(status['queued']) &&
    typeof status['postponed'] === 'boolean' &&
    isTextOrNull(status['nextAutomatic']) &&
    (status['last'] === null || isReport(status['last'])) &&
    isObject(schedule) &&
    isCountOrNull(schedule['intervalHours']) &&
    isCountOrNull(schedule['keep']) &&
    isObject(limits) &&
    isCount(limits['maxUploadBytes'])
  );
}

const isAccepted = (value: unknown): value is { requested: boolean } =>
  isObject(value) && value['requested'] === true;
const isNothing = (value: unknown): value is null => value === null;

/** The backup resources the interface uses (`docs/modules/swr-api.md#backups`). */
export interface BackupApi {
  getBackups: (options?: { signal?: AbortSignal }) => Promise<BackupList>;
  createBackup: () => Promise<{ requested: boolean }>;
  verifyBackup: (id: string) => Promise<{ requested: boolean }>;
  restoreBackup: (id: string) => Promise<{ requested: boolean }>;
  removeBackup: (id: string) => Promise<null>;
  /** Uploads a file and verifies it (`restore` false) or restores it (`restore` true). */
  uploadBackup: (file: Blob, restore: boolean) => Promise<{ requested: boolean }>;
  /** The address of the download of a backup. */
  downloadUrl: (id: string) => string;
}

const BASE = '/api/v1/backups';
const backupPath = (id: string) => `${BASE}/${encodeURIComponent(id)}`;

/** The backup resources over a client. */
export function backupApi(client: Pick<ApiClient, 'request'>): BackupApi {
  const { request } = client;
  return {
    getBackups: (options) => request(BASE, isBackupList, options),
    createBackup: () => request(BASE, isAccepted, { method: 'POST' }),
    verifyBackup: (id) => request(`${backupPath(id)}/verify`, isAccepted, { method: 'POST' }),
    restoreBackup: (id) =>
      request(`${backupPath(id)}/restore`, isAccepted, { method: 'POST', body: { confirm: true } }),
    removeBackup: (id) => request(backupPath(id), isNothing, { method: 'DELETE' }),
    uploadBackup: (file, restore) =>
      request(restore ? `${BASE}/upload/restore?confirm=true` : `${BASE}/upload/verify`, isAccepted, {
        method: 'POST',
        rawBody: file,
        contentType: BACKUP_MEDIA_TYPE,
        timeoutMs: UPLOAD_TIMEOUT_MS,
      }),
    downloadUrl: (id) => `${backupPath(id)}/download`,
  };
}
