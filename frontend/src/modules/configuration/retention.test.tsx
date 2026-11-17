// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import {
  isRetentionPolicy,
  isRetentionPreview,
  isRetentionRuns,
  isRetentionStatus,
  retentionApi,
  type RetentionApi,
  type RetentionPolicy,
  type RetentionPreview,
  type RetentionRuns,
  type RetentionStatus,
} from '../../api/retention';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { editorOf, fromDraft, toDraft } from './fieldModel';
import { RetentionPanel } from './RetentionPanel';

const POLICY: RetentionPolicy = {
  id: 'old-images',
  name: 'Old images',
  enabled: false,
  action: 'delete',
  area: 'products',
  satellite: 'goes-19',
  productType: null,
  maxAgeDays: 30,
  digest: 'd1',
};

const STATUS: RetentionStatus = {
  state: 'Stopped',
  reason: null,
  runningPolicy: null,
  nextRun: null,
  intervalMinutes: 60,
  policies: [POLICY],
};

const PREVIEW: RetentionPreview = {
  policyId: 'old-images',
  digest: 'd1',
  count: 3,
  totalBytes: 3 * 1024 * 1024,
  items: [
    {
      id: 'a',
      area: 'products',
      path: 'goes-19/2026/10/01/image/a.png',
      sizeBytes: 1024 * 1024,
      sizeOnDiskBytes: 1024 * 1024,
      productTime: '2026-10-01T00:00:00.000Z',
      satellite: 'goes-19',
      productType: 'image',
      dependants: 0,
    },
    {
      id: 'b',
      area: 'products',
      path: 'goes-19/2026/10/02/image/b.png',
      sizeBytes: 1024 * 1024,
      sizeOnDiskBytes: null,
      productTime: '2026-10-02T00:00:00.000Z',
      satellite: 'goes-19',
      productType: 'image',
      dependants: 2,
    },
  ],
  nextCursor: '2',
};

const RUNS: RetentionRuns = {
  items: [
    {
      id: 'r1',
      policyId: 'old-images',
      policyName: 'Old images',
      action: 'delete',
      criterion: 'maxAgeDays=30',
      trigger: 'manual',
      startedAt: '2026-11-17T10:00:00.000Z',
      endedAt: '2026-11-17T10:00:02.000Z',
      outcome: 'completed',
      outcomeDetail: null,
      filesRemoved: 12,
      bytesReleased: 5 * 1024 * 1024,
      errors: 0,
    },
  ],
  total: 1,
  nextCursor: null,
};

function fakeApi(status: RetentionStatus = STATUS): RetentionApi & { readonly calls: Record<string, ReturnType<typeof vi.fn>> } {
  const calls = {
    save: vi.fn(() => Promise.resolve(POLICY)),
    enable: vi.fn(() => Promise.resolve({ ...POLICY, enabled: true })),
    disable: vi.fn(() => Promise.resolve(POLICY)),
    run: vi.fn(() => Promise.resolve({ requested: true })),
    remove: vi.fn(() => Promise.resolve(null)),
    preview: vi.fn(() => Promise.resolve(PREVIEW)),
  };
  return {
    calls,
    getRetention: () => Promise.resolve(status),
    getRetentionRuns: () => Promise.resolve(RUNS),
    saveRetentionPolicy: calls.save,
    enableRetentionPolicy: calls.enable,
    disableRetentionPolicy: calls.disable,
    runRetentionPolicy: calls.run,
    removeRetentionPolicy: calls.remove,
    previewRetentionPolicy: calls.preview,
  };
}

async function show(api: RetentionApi) {
  render(
    <TestProviders>
      <RetentionPanel api={api} />
    </TestProviders>,
  );
  await screen.findByRole('table', { name: 'Retention policies' });
}

describe('retention api', () => {
  it('reads the shapes the server sends and refuses others', () => {
    expect(isRetentionStatus(STATUS)).toBe(true);
    expect(isRetentionPreview(PREVIEW)).toBe(true);
    expect(isRetentionRuns(RUNS)).toBe(true);
    expect(isRetentionPolicy({ ...POLICY, maxFiles: 3 })).toBe(false);
    expect(isRetentionPolicy({ ...POLICY, area: 'tmp' })).toBe(false);
    expect(isRetentionPreview({ ...PREVIEW, count: -1 })).toBe(false);
  });

  it('sends the policy without its flag and the digest of the preview', async () => {
    const request = vi.fn(() => Promise.resolve(POLICY));
    const api = retentionApi({ request: request as never });
    await api.saveRetentionPolicy('old-images', {
      name: 'Old images',
      area: 'products',
      satellite: null,
      productType: 'image',
      criterion: 'maxFiles',
      limit: 10,
    });
    expect(request).toHaveBeenLastCalledWith('/api/v1/storage/retention/policies/old-images', expect.any(Function), {
      method: 'PUT',
      body: { name: 'Old images', action: 'delete', area: 'products', satellite: null, productType: 'image', maxFiles: 10 },
    });
    await api.enableRetentionPolicy('old-images', 'd1');
    expect(request).toHaveBeenLastCalledWith('/api/v1/storage/retention/policies/old-images/enable', expect.any(Function), {
      method: 'POST',
      body: { digest: 'd1' },
    });
  });

  it('keeps the policies out of the generated storage form', () => {
    const field = {
      key: 'storage.retentionPolicies',
      kind: { type: 'retentionPolicies' },
      default: {},
      minimum: null,
      maximum: null,
      maxLength: 64,
      maxItems: 32,
      unit: null,
      items: null,
      restartRequired: false,
      affectsReception: false,
      environment: null,
      descriptionKey: 'config.storage.retentionPolicies',
      secret: false,
    } as const;
    expect(editorOf(field as never)).toBe('retention');
    const stored = { 'old-images': { name: 'Old images', enabled: true, area: 'all', maxFiles: 1 } };
    // Saving the other options of the section sends the policies exactly as they are.
    expect(fromDraft(field as never, toDraft(field as never, stored))).toEqual({ ok: true, value: stored });
  });
});

describe('RetentionPanel', () => {
  it('lists the policies with their target, criterion and flag, and the run history', async () => {
    await show(fakeApi());
    const policies = screen.getByRole('table', { name: 'Retention policies' });
    const row = within(policies).getByRole('row', { name: /Old images/ });
    expect(within(row).getByText('Received products · goes-19 · any product type')).toBeTruthy();
    expect(within(row).getByText('the last 30 days')).toBeTruthy();
    expect(within(row).getByText('Disabled')).toBeTruthy();
    // A disabled policy cannot be run.
    expect(screen.getByRole<HTMLButtonElement>('button', { name: 'Run the policy Old images now' }).disabled).toBe(true);
    const history = screen.getByRole('table', { name: 'Retention runs, newest first' });
    expect(within(history).getByText('Completed')).toBeTruthy();
    expect(within(history).getByText('5 MiB')).toBeTruthy();
    expect(screen.getByText('Stopped')).toBeTruthy();
  });

  it('enables a policy only after showing its preview, with the digest of that preview', async () => {
    const api = fakeApi();
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: 'Enable the policy Old images' }));
    const dialog = await screen.findByRole('dialog', { name: 'Enable Old images' });
    const confirm = within(dialog).getByRole('button', { name: 'Enable the policy' });
    await within(dialog).findByText('3 files, 3 MiB (from the stored references), are selected now, oldest first.');
    expect(api.calls['preview']).toHaveBeenCalledWith('old-images', 50);
    // A file missing on disk is said so, never estimated; derived versions are counted.
    expect(within(dialog).getByText('Unavailable (missing)')).toBeTruthy();
    expect(within(dialog).getByText(/and 2 derived versions/)).toBeTruthy();
    expect(within(dialog).getByText('Showing the 2 oldest of 3 files.')).toBeTruthy();
    expect(api.calls['enable']).not.toHaveBeenCalled();
    expect(await accessibilityViolations(document.body)).toEqual([]);
    await act(async () => {
      fireEvent.click(confirm);
      await Promise.resolve();
    });
    expect(api.calls['enable']).toHaveBeenCalledWith('old-images', 'd1');
  });

  it('cannot confirm while the preview is not there, nor after it failed', async () => {
    const api = {
      ...fakeApi(),
      previewRetentionPolicy: () =>
        Promise.reject(new ApiClientError({ kind: 'api', code: 'storage.database_busy', message: 'The database is busy.', status: 503 })),
    };
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: 'Enable the policy Old images' }));
    const dialog = await screen.findByRole('dialog', { name: 'Enable Old images' });
    await within(dialog).findByText('The database is busy.');
    const confirm = within(dialog).getByRole<HTMLButtonElement>('button', { name: 'Enable the policy' });
    expect(confirm.disabled).toBe(true);
    fireEvent.click(confirm);
    expect(api.calls['enable']).not.toHaveBeenCalled();
  });

  it('runs an enabled policy only after its preview and disables it directly', async () => {
    const api = fakeApi({ ...STATUS, state: 'Available', policies: [{ ...POLICY, enabled: true }] });
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: 'Run the policy Old images now' }));
    const dialog = await screen.findByRole('dialog', { name: 'Run Old images now' });
    await within(dialog).findByText(/3 files, 3 MiB/);
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Delete these files now' }));
      await Promise.resolve();
    });
    expect(api.calls['run']).toHaveBeenCalledWith('old-images', 'd1');
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Disable the policy Old images' }));
      await Promise.resolve();
    });
    expect(api.calls['disable']).toHaveBeenCalledWith('old-images');
  });

  it('creates a policy from the editor and shows the problems the server reports at their field', async () => {
    const refused = new ApiClientError({
      kind: 'api',
      code: 'config.validation_failed',
      message: 'The configuration is not valid.',
      status: 400,
      fields: [{ field: 'storage.retentionPolicies.cap.maxFiles', code: 'config.out_of_range', message: 'out of range' }],
    });
    const save = vi.fn<RetentionApi['saveRetentionPolicy']>(() => Promise.reject(refused));
    const api = { ...fakeApi({ ...STATUS, policies: [] }), saveRetentionPolicy: save };
    render(
      <TestProviders>
        <RetentionPanel api={api} />
      </TestProviders>,
    );
    await screen.findByText('No retention policy: every received file is kept.');
    fireEvent.click(screen.getByRole('button', { name: 'Add policy' }));
    const dialog = await screen.findByRole('dialog', { name: 'New retention policy' });
    // Checked here before sending: an identifier and a whole number.
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'Bad Id' } });
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Cap' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText(/Use 1 to 64 lowercase letters/)).toBeTruthy();
    expect(save).not.toHaveBeenCalled();
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'cap' } });
    fireEvent.change(within(dialog).getByLabelText('Criterion'), { target: { value: 'maxFiles' } });
    fireEvent.change(within(dialog).getByLabelText(/Maximum number of files/), { target: { value: '5' } });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(save).toHaveBeenCalledWith('cap', {
      name: 'Cap',
      area: 'products',
      satellite: null,
      productType: null,
      criterion: 'maxFiles',
      limit: 5,
    });
    expect(await within(dialog).findByText('The number is outside the accepted range ({minimum} to {maximum}).')).toBeTruthy();
  });

  it('removes a policy after a confirmation that says no file is deleted', async () => {
    const api = fakeApi();
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: 'Remove the policy Old images' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove the policy?' });
    expect(within(dialog).getByText('The policy Old images is removed; no file is deleted.')).toBeTruthy();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
      await Promise.resolve();
    });
    expect(api.calls['remove']).toHaveBeenCalledWith('old-images');
  });

  it('reads the application resources once, not again at every render', async () => {
    const fetch = vi.fn((input: RequestInfo | URL) =>
      Promise.resolve(
        new Response(JSON.stringify((typeof input === 'string' ? input : input instanceof URL ? input.href : input.url).includes('/runs') ? RUNS : { ...STATUS, policies: [] }), {
          status: 200,
          headers: { 'Content-Type': 'application/json' },
        }),
      ),
    );
    vi.stubGlobal('fetch', fetch);
    try {
      render(
        <TestProviders>
          <RetentionPanel />
        </TestProviders>,
      );
      await screen.findByText('No retention policy: every received file is kept.');
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 50));
      });
      expect(fetch).toHaveBeenCalledTimes(2);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('is operable from the keyboard and has no accessibility violation in either theme', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <RetentionPanel api={fakeApi()} />
      </TestProviders>,
    );
    await show(fakeApi());
    const enable = screen.getByRole('button', { name: 'Enable the policy Old images' });
    enable.focus();
    expect(document.activeElement).toBe(enable);
    fireEvent.click(enable);
    const dialog = await screen.findByRole('dialog', { name: 'Enable Old images' });
    expect(dialog.contains(document.activeElement)).toBe(true);
  });
});
