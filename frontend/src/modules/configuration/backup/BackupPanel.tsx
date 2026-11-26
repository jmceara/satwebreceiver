// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useEffect, useRef, useState } from 'react';

import { api as applicationApi } from '../../../api';
import {
  BACKUP_EXTENSION,
  backupApi,
  type BackupApi,
  type BackupInfo,
  type BackupJobReport,
} from '../../../api/backup';
import { isApiClientError } from '../../../api/errors';
import { useRequest } from '../../../api/useRequest';
import { Can } from '../../../app/permissions';
import { Alert } from '../../../components/Alert';
import { Badge } from '../../../components/Badge';
import { Button } from '../../../components/Button';
import { ConfirmDialog } from '../../../components/ConfirmDialog';
import { LoadingIndicator } from '../../../components/LoadingIndicator';
import { formatBytes } from '../../../components/bytes';
import { useToast } from '../../../components/toastContext';
import { useI18n } from '../../../i18n/useI18n';

/** One instance for the application: a new one at each render would reload the panel forever. */
export const APPLICATION_BACKUPS = backupApi(applicationApi);

/** How often the list is read again while a job runs, in milliseconds. */
export const POLL_MS = 1_000;

/** What the confirmation dialog asks for. */
type Confirming =
  | { readonly kind: 'restore'; readonly backup: BackupInfo }
  | { readonly kind: 'restoreFile'; readonly file: File }
  | { readonly kind: 'remove'; readonly backup: BackupInfo };

/**
 * The backups of the station, in the Storage section of the Configuration (task 030): the stored
 * backups with download, verification, restore and removal, a new backup on demand, and the
 * verification or restore of a file chosen by the operator. Every operation runs on the server, one
 * at a time; the panel reads the list again while one runs and shows how the last one ended. Every
 * rule is the server's: the panel sends nothing it has checked itself but the size of a file.
 */
export function BackupPanel({ api = APPLICATION_BACKUPS }: { readonly api?: BackupApi | undefined }) {
  const { t, formatNumber, formatDateTime, translateError } = useI18n();
  const toasts = useToast();
  const load = useCallback((signal: AbortSignal) => api.getBackups({ signal }), [api]);
  const list = useRequest(load);
  const [confirming, setConfirming] = useState<Confirming | null>(null);
  const [sending, setSending] = useState(false);
  const [uploadRestore, setUploadRestore] = useState(false);
  const fileInput = useRef<HTMLInputElement>(null);

  const data = list.data;
  const active = data !== null && (data.status.running !== null || data.status.queued !== null);
  const { reload } = list;
  useEffect(() => {
    if (!active) return undefined;
    const timer = setInterval(reload, POLL_MS);
    return () => {
      clearInterval(timer);
    };
  }, [active, reload]);

  const bytes = (value: number) => formatBytes(value, formatNumber);
  const time = (value: string) => formatDateTime(new Date(value), 'utc');
  const busy = sending || active;
  const fail = (error: unknown) => {
    toasts.notify({
      role: 'error',
      message: isApiClientError(error) ? translateError(error.code) : t('backup.failed'),
    });
  };
  const send = async (operation: () => Promise<unknown>) => {
    setSending(true);
    try {
      await operation();
      toasts.notify({ role: 'success', message: t('backup.requested') });
    } catch (error) {
      fail(error);
    } finally {
      setSending(false);
      reload();
    }
  };

  const chooseFile = (restore: boolean) => {
    setUploadRestore(restore);
    fileInput.current?.click();
  };
  const fileChosen = (file: File | undefined) => {
    if (fileInput.current !== null) fileInput.current.value = '';
    if (file === undefined || data === null) return;
    if (file.size > data.limits.maxUploadBytes) {
      toasts.notify({ role: 'error', message: t('backup.tooLarge', { size: bytes(data.limits.maxUploadBytes) }) });
      return;
    }
    if (uploadRestore) {
      setConfirming({ kind: 'restoreFile', file });
    } else {
      void send(() => api.uploadBackup(file, false));
    }
  };
  const confirm = () => {
    const current = confirming;
    setConfirming(null);
    if (current === null) return;
    if (current.kind === 'restore') void send(() => api.restoreBackup(current.backup.id));
    else if (current.kind === 'restoreFile') void send(() => api.uploadBackup(current.file, true));
    else void send(() => api.removeBackup(current.backup.id));
  };

  return (
    <section className="backup" aria-labelledby="backup-title">
      <div className="sdr-editor-head">
        <h3 id="backup-title" className="sdr-heading">
          {t('backup.title')}
        </h3>
      </div>
      <p className="field-help">{t('backup.intro')}</p>
      {list.status === 'error' && data === null && (
        <Alert tone="error" title={t('backup.unavailable')}>
          {isApiClientError(list.error) ? translateError(list.error.code) : t('backup.failed')}
        </Alert>
      )}
      {data === null && list.status !== 'error' && <LoadingIndicator />}
      {data !== null && (
        <>
          <p className="field-help" aria-live="polite">
            {data.status.running !== null || data.status.queued !== null
              ? t(`backup.running.${data.status.running ?? data.status.queued ?? 'create'}`)
              : data.status.postponed
                ? t('backup.postponed')
                : data.status.nextAutomatic !== null
                  ? t('backup.next', { time: time(data.status.nextAutomatic) })
                  : t('backup.automaticOff')}
          </p>
          {data.status.last !== null && !active && <LastResult report={data.status.last} />}
          {data.backups.length === 0 ? (
            <p className="sdr-unavailable">{t('backup.none')}</p>
          ) : (
            <div className="playback-scroll">
              <table className="playback-table">
                <caption className="visually-hidden">{t('backup.caption')}</caption>
                <thead>
                  <tr>
                    <th scope="col">{t('backup.created')}</th>
                    <th scope="col">{t('backup.kind')}</th>
                    <th scope="col">{t('backup.size')}</th>
                    <th scope="col">{t('backup.actions')}</th>
                  </tr>
                </thead>
                <tbody>
                  {data.backups.map((backup) => (
                    <tr key={backup.id}>
                      <th scope="row">{time(backup.createdAt)}</th>
                      <td>
                        <Badge tone={backup.kind === 'safety' ? 'attention' : backup.kind === 'manual' ? 'identity' : 'info'}>
                          {t(`backup.kinds.${backup.kind}`)}
                        </Badge>
                      </td>
                      <td>{bytes(backup.size)}</td>
                      <td>
                        <Can permission="backup.manage">
                          <div className="sdr-card-actions">
                            <a
                              className="button button-secondary"
                              href={api.downloadUrl(backup.id)}
                              download={`${backup.id}${BACKUP_EXTENSION}`}
                              aria-label={t('backup.downloadOf', { id: backup.id })}
                            >
                              {t('backup.download')}
                            </a>
                            <Button
                              disabled={busy}
                              aria-label={t('backup.verifyOf', { id: backup.id })}
                              onClick={() => void send(() => api.verifyBackup(backup.id))}
                            >
                              {t('backup.verify')}
                            </Button>
                            <Button
                              variant="danger"
                              disabled={busy}
                              aria-label={t('backup.restoreOf', { id: backup.id })}
                              onClick={() => {
                                setConfirming({ kind: 'restore', backup });
                              }}
                            >
                              {t('backup.restore')}
                            </Button>
                            <Button
                              variant="danger"
                              disabled={busy}
                              aria-label={t('backup.removeOf', { id: backup.id })}
                              onClick={() => {
                                setConfirming({ kind: 'remove', backup });
                              }}
                            >
                              {t('common.delete')}
                            </Button>
                          </div>
                        </Can>
                      </td>
                    </tr>
                  ))}
                </tbody>
              </table>
            </div>
          )}
          <div className="structured-actions">
            <Can permission="backup.manage">
              <Button variant="primary" disabled={busy} onClick={() => void send(() => api.createBackup())}>
                {t('backup.create')}
              </Button>
              <Button
                disabled={busy}
                onClick={() => {
                  chooseFile(false);
                }}
              >
                {t('backup.verifyFile')}
              </Button>
              <Button
                variant="danger"
                disabled={busy}
                onClick={() => {
                  chooseFile(true);
                }}
              >
                {t('backup.restoreFile')}
              </Button>
              <input
                ref={fileInput}
                type="file"
                className="visually-hidden"
                tabIndex={-1}
                aria-label={t('backup.chooseFile')}
                accept={BACKUP_EXTENSION}
                onChange={(event) => {
                  fileChosen(event.target.files?.[0]);
                }}
              />
            </Can>
            <Button variant="ghost" onClick={reload}>
              {t('backup.refresh')}
            </Button>
            <span className="field-help">{t('backup.maxUpload', { size: bytes(data.limits.maxUploadBytes) })}</span>
          </div>
        </>
      )}
      <ConfirmDialog
        open={confirming !== null}
        title={confirming?.kind === 'remove' ? t('backup.confirmRemoveTitle') : t('backup.confirmRestoreTitle')}
        message={
          confirming === null
            ? ''
            : confirming.kind === 'remove'
              ? t('backup.confirmRemove', { id: confirming.backup.id })
              : t('backup.confirmRestore', {
                  source: confirming.kind === 'restore' ? confirming.backup.id : confirming.file.name,
                })
        }
        confirmLabel={confirming?.kind === 'remove' ? t('backup.remove') : t('backup.confirm')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onConfirm={confirm}
        onCancel={() => {
          setConfirming(null);
        }}
      />
    </section>
  );
}

/** How the last operation ended. */
function LastResult({ report }: { readonly report: BackupJobReport }) {
  const { t, formatNumber, formatDateTime, translateError } = useI18n();
  const operation = t(`backup.result.${report.kind}`);
  const source = report.source === 'upload' ? t('backup.uploadSource') : report.source;
  return (
    <Alert
      tone={report.ok ? 'success' : 'error'}
      title={report.ok ? t('backup.result.ok', { operation }) : t('backup.result.failed', { operation })}
    >
      {source !== null && <p>{t('backup.source', { source })}</p>}
      {report.error !== null && (
        <>
          <p>{translateError(report.error.code)}</p>
          {report.error.detail !== '' && <p className="field-help">{t('backup.detail', { detail: report.error.detail })}</p>}
        </>
      )}
      {report.verified !== null && (
        <p>
          {t('backup.verifiedFrom', {
            application: report.verified.application,
            time: formatDateTime(new Date(report.verified.createdAt), 'utc'),
            engine: report.verified.databaseEngine,
            records: formatNumber(report.verified.records),
            tables: formatNumber(report.verified.tables),
          })}
          {report.kind === 'verify' && (report.verified.configurationMigrated || report.verified.databaseMigrated)
            ? ` ${t('backup.migrates')}`
            : ''}
        </p>
      )}
      {report.restored !== null && (
        <>
          <p>{t('backup.safety', { id: report.restored.safetyBackup })}</p>
          {report.restored.restartRequired.length > 0 && (
            <p>{t('backup.restart', { keys: report.restored.restartRequired.join(', ') })}</p>
          )}
          <p>{t('backup.restartAdvice')}</p>
        </>
      )}
    </Alert>
  );
}
