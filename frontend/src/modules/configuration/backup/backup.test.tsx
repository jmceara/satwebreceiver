// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../../api/errors';
import { backupApi, isBackupList, type BackupApi, type BackupList } from '../../../api/backup';
import { PermissionsProvider } from '../../../app/permissions';
import { accessibilityViolations } from '../../../test/axe';
import { TestProviders } from '../../../test/providers';
import { expectAccessibleInBothThemes } from '../../../test/themes';
import { BackupPanel } from './BackupPanel';

const MANUAL = { id: 'backup-20261125T143000Z-manual', kind: 'manual', createdAt: '2026-11-25T14:30:00.000Z', size: 20_480 } as const;
const SAFETY = { id: 'backup-20261125T150000Z-safety', kind: 'safety', createdAt: '2026-11-25T15:00:00.000Z', size: 19_000 } as const;

const LIST: BackupList = {
  backups: [SAFETY, MANUAL],
  status: { running: null, queued: null, postponed: false, nextAutomatic: '2026-11-26T14:30:00.000Z', last: null },
  schedule: { intervalHours: 24, keep: 7 },
  limits: { maxUploadBytes: 1024 },
};

function fakeApi(list: BackupList = LIST): BackupApi & { calls: string[] } {
  const calls: string[] = [];
  const accepted = (call: string) => () => {
    calls.push(call);
    return Promise.resolve({ requested: true });
  };
  return {
    calls,
    getBackups: () => Promise.resolve(list),
    createBackup: accepted('create'),
    verifyBackup: (id) => accepted(`verify ${id}`)(),
    restoreBackup: (id) => accepted(`restore ${id}`)(),
    removeBackup: (id) => {
      calls.push(`remove ${id}`);
      return Promise.resolve(null);
    },
    uploadBackup: (file, restore) => accepted(`upload ${restore ? 'restore' : 'verify'} ${(file as File).name}`)(),
    downloadUrl: (id) => `/api/v1/backups/${id}/download`,
  };
}

async function show(api: BackupApi, granted = new Set(['config.view', 'backup.manage'])) {
  render(
    <TestProviders>
      <PermissionsProvider granted={granted}>
        <BackupPanel api={api} />
      </PermissionsProvider>
    </TestProviders>,
  );
  await screen.findByRole('table', { name: 'Stored backups' });
}

describe('backup api', () => {
  it('reads the shapes the server sends and refuses others', () => {
    expect(isBackupList(LIST)).toBe(true);
    expect(isBackupList({ ...LIST, backups: [{ ...MANUAL, kind: 'other' }] })).toBe(false);
    expect(isBackupList({ ...LIST, limits: {} })).toBe(false);
    const report = {
      kind: 'restore',
      source: 'upload',
      startedAt: 'a',
      finishedAt: 'b',
      ok: false,
      error: { code: 'storage.backup_invalid', detail: 'checksum' },
      created: null,
      verified: null,
      restored: null,
    };
    expect(isBackupList({ ...LIST, status: { ...LIST.status, last: report } })).toBe(true);
    expect(isBackupList({ ...LIST, status: { ...LIST.status, last: { ...report, error: 'x' } } })).toBe(false);
  });

  it('sends the confirmation of a restore and uploads the file as it is, with the backup type', async () => {
    const request = vi.fn(() => Promise.resolve({ requested: true }));
    const api = backupApi({ request: request as never });
    await api.restoreBackup('backup-20261125T143000Z-manual');
    expect(request).toHaveBeenLastCalledWith(
      '/api/v1/backups/backup-20261125T143000Z-manual/restore',
      expect.any(Function),
      { method: 'POST', body: { confirm: true } },
    );
    const file = new Blob(['x']);
    await api.uploadBackup(file, true);
    expect(request).toHaveBeenLastCalledWith(
      '/api/v1/backups/upload/restore?confirm=true',
      expect.any(Function),
      expect.objectContaining({ method: 'POST', rawBody: file, contentType: 'application/vnd.satwebreceiver.backup' }),
    );
    await api.uploadBackup(file, false);
    expect(request).toHaveBeenLastCalledWith('/api/v1/backups/upload/verify', expect.any(Function), expect.anything());
  });
});

describe('backup panel', () => {
  it('lists the backups with their kind and size, the next automatic backup and the upload limit', async () => {
    await show(fakeApi());
    const table = screen.getByRole('table', { name: 'Stored backups' });
    const [, safety, manual] = within(table).getAllByRole('row');
    expect(within(table).getAllByRole('row')).toHaveLength(3);
    expect(within(safety as HTMLElement).getByText('Safety (before a restore)')).toBeInTheDocument();
    expect(within(manual as HTMLElement).getByText('Manual')).toBeInTheDocument();
    expect(screen.getByText(/Next automatic backup:/)).toBeInTheDocument();
    expect(screen.getByText(/Largest file accepted:/)).toBeInTheDocument();
    const download = screen.getByRole('link', { name: `Download backup ${MANUAL.id}` });
    expect(download).toHaveAttribute('href', `/api/v1/backups/${MANUAL.id}/download`);
  });

  it('creates and verifies on demand, and restores and deletes only after a confirmation', async () => {
    const api = fakeApi();
    await show(api);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Create backup' }));
      await Promise.resolve();
    });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: `Verify backup ${MANUAL.id}` }));
      await Promise.resolve();
    });
    expect(api.calls).toEqual(['create', `verify ${MANUAL.id}`]);

    fireEvent.click(screen.getByRole('button', { name: `Restore backup ${MANUAL.id}` }));
    const dialog = await screen.findByRole('dialog', { name: 'Restore this backup?' });
    expect(within(dialog).getByText(/safety backup of the current state is made first/)).toBeInTheDocument();
    fireEvent.click(within(dialog).getByRole('button', { name: 'Cancel' }));
    expect(api.calls).toHaveLength(2);
    fireEvent.click(screen.getByRole('button', { name: `Restore backup ${MANUAL.id}` }));
    await act(async () => {
      fireEvent.click(within(await screen.findByRole('dialog')).getByRole('button', { name: 'Restore' }));
      await Promise.resolve();
    });
    expect(api.calls).toContain(`restore ${MANUAL.id}`);

    fireEvent.click(screen.getByRole('button', { name: `Delete backup ${SAFETY.id}` }));
    const remove = await screen.findByRole('dialog', { name: 'Delete this backup?' });
    await act(async () => {
      fireEvent.click(within(remove).getByRole('button', { name: 'Delete' }));
      await Promise.resolve();
    });
    expect(api.calls).toContain(`remove ${SAFETY.id}`);
  });

  it('verifies a chosen file at once, restores one after a confirmation, and refuses one above the limit', async () => {
    const api = fakeApi();
    await show(api);
    const input = screen.getByLabelText('Backup file');
    fireEvent.click(screen.getByRole('button', { name: 'Verify a file' }));
    await act(async () => {
      fireEvent.change(input, { target: { files: [new File(['x'], 'station.swrbak')] } });
      await Promise.resolve();
    });
    expect(api.calls).toEqual(['upload verify station.swrbak']);

    fireEvent.click(screen.getByRole('button', { name: 'Restore from a file' }));
    fireEvent.change(input, { target: { files: [new File(['x'], 'other.swrbak')] } });
    const dialog = await screen.findByRole('dialog', { name: 'Restore this backup?' });
    expect(within(dialog).getByText(/other\.swrbak/)).toBeInTheDocument();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Restore' }));
      await Promise.resolve();
    });
    expect(api.calls).toContain('upload restore other.swrbak');

    fireEvent.click(screen.getByRole('button', { name: 'Verify a file' }));
    fireEvent.change(input, { target: { files: [new File(['x'.repeat(2048)], 'big.swrbak')] } });
    expect(await screen.findByText(/The file is larger than/)).toBeInTheDocument();
    expect(api.calls).not.toContain('upload verify big.swrbak');
  });

  it('shows how the last operation ended, with the safety backup and the options that need a restart', async () => {
    await show(
      fakeApi({
        ...LIST,
        status: {
          ...LIST.status,
          last: {
            kind: 'restore',
            source: MANUAL.id,
            startedAt: '2026-11-25T15:00:00.000Z',
            finishedAt: '2026-11-25T15:00:05.000Z',
            ok: true,
            error: null,
            created: null,
            verified: {
              kind: 'manual',
              application: '0.4.0',
              createdAt: '2026-11-25T14:30:00Z',
              databaseEngine: 'sqlite',
              configurationSchemaVersion: 2,
              databaseSchemaVersion: 19,
              configurationMigrated: false,
              databaseMigrated: false,
              tables: 20,
              records: 1234,
              contentBytes: 50_000,
            },
            restored: { safetyBackup: SAFETY.id, restartRequired: ['network.port'], records: 1234 },
          },
        },
      }),
    );
    expect(screen.getByText('Restore: done')).toBeInTheDocument();
    expect(screen.getByText(`Safety backup of the previous state: ${SAFETY.id}.`)).toBeInTheDocument();
    expect(screen.getByText('Restart the application to apply: network.port.')).toBeInTheDocument();
  });

  it('shows a refused verification with its translated reason and detail', async () => {
    await show(
      fakeApi({
        ...LIST,
        status: {
          ...LIST.status,
          last: {
            kind: 'verify',
            source: 'upload',
            startedAt: 'a',
            finishedAt: 'b',
            ok: false,
            error: { code: 'storage.backup_invalid', detail: 'checksum' },
            created: null,
            verified: null,
            restored: null,
          },
        },
      }),
    );
    expect(screen.getByText('Verification: failed')).toBeInTheDocument();
    expect(screen.getByText('The file is not a valid backup.')).toBeInTheDocument();
    expect(screen.getByText('Detail: checksum')).toBeInTheDocument();
    expect(screen.getByText('Backup: the uploaded file')).toBeInTheDocument();
  });

  it('disables the operations while a job runs and reads the list again until it ends', async () => {
    vi.useFakeTimers({ shouldAdvanceTime: true });
    try {
      let reads = 0;
      const running: BackupList = { ...LIST, status: { ...LIST.status, running: 'restore' } };
      const api = { ...fakeApi(), getBackups: () => Promise.resolve(++reads < 3 ? running : LIST) };
      await show(api);
      expect(screen.getByText('Restoring…')).toBeInTheDocument();
      expect(screen.getByRole('button', { name: 'Create backup' })).toBeDisabled();
      for (let step = 0; step < 5 && reads < 3; step += 1) {
        await act(async () => {
          await vi.advanceTimersByTimeAsync(1_100);
        });
      }
      expect(reads).toBeGreaterThanOrEqual(3);
      await screen.findByText(/Next automatic backup:/);
      expect(screen.getByRole('button', { name: 'Create backup' })).toBeEnabled();
    } finally {
      vi.useRealTimers();
    }
  });

  it('reports a refused request with the message of its code', async () => {
    const api = {
      ...fakeApi(),
      createBackup: () => Promise.reject(new ApiClientError({ kind: 'api', status: 409, code: 'storage.backup_busy', message: 'busy' })),
    };
    await show(api);
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Create backup' }));
      await Promise.resolve();
    });
    expect(await screen.findByText('A backup operation is already in progress. Wait for it to end.')).toBeInTheDocument();
  });

  it('shows the list without the operations to a user without backup.manage', async () => {
    await show(fakeApi(), new Set(['config.view']));
    expect(screen.queryByRole('button', { name: 'Create backup' })).toBeNull();
    expect(screen.queryByRole('link', { name: /^Download/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Restore/ })).toBeNull();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeInTheDocument();
  });

  it('has no accessibility violation in either theme and keeps the focus in the confirmation', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <BackupPanel api={fakeApi()} />
      </TestProviders>,
    );
    await show(fakeApi());
    expect(await accessibilityViolations(document.body)).toEqual([]);
    fireEvent.click(screen.getByRole('button', { name: `Restore backup ${MANUAL.id}` }));
    const dialog = await screen.findByRole('dialog', { name: 'Restore this backup?' });
    expect(dialog.contains(document.activeElement)).toBe(true);
  });
});
