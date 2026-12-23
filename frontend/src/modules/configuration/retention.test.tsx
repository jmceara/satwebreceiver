// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it, vi } from 'vitest';

import { ApiClientError } from '../../api/errors';
import {
  isRetentionPolicy,
  isRetentionPreview,
  isRetentionProductTypes,
  isRetentionRuns,
  isRetentionStatus,
  retentionApi,
  type RetentionApi,
  type RetentionPolicy,
  type RetentionPreview,
  type RetentionProductTypes,
  type RetentionRuns,
  type RetentionStatus,
} from '../../api/retention';
import { accessibilityViolations } from '../../test/axe';
import { PermissionsProvider } from '../../app/permissions';
import { renderCollectionScreen, type StyleOptions } from '../../test/collection';
import { RetentionPoliciesPage } from '../retention-policies/RetentionPoliciesPage';
import { editorOf, fromDraft, toDraft } from './fieldModel';

const POLICY: RetentionPolicy = {
  id: 'old-images',
  name: 'Old images',
  enabled: false,
  action: 'delete',
  area: 'products',
  satellites: ['goes-19'],
  productTypes: [],
  statuses: [],
  maxAge: { value: 30, unit: 'days' },
  digest: 'd1',
};

const STATUS: RetentionStatus = {
  state: 'Stopped',
  reason: null,
  runningPolicy: null,
  nextRun: null,
  intervalMinutes: 60,
  compactionVerifyFailed: 0,
  policies: [POLICY],
};

const COMPACTION: RetentionPolicy = {
  id: 'compact-old',
  name: 'Compact old images',
  enabled: false,
  action: 'compactLossless',
  area: 'products',
  satellites: [],
  productTypes: ['image-abi'],
  statuses: [],
  maxAge: { value: 30, unit: 'days' },
  digest: 'c1',
};


const PREVIEW: RetentionPreview = {
  policyId: 'old-images',
  digest: 'd1',
  count: 3,
  totalBytes: 3 * 1024 * 1024,
  estimate: null,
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

const COMPACTION_PREVIEW: RetentionPreview = {
  ...PREVIEW,
  policyId: 'compact-old',
  digest: 'c1',
  estimate: { samples: 4, sampleBytesBefore: 4_000_000, sampleBytesAfter: 3_000_000, savingBytes: 750_000 },
};

const RUNS: RetentionRuns = {
  items: [
    {
      id: 'r1',
      policyId: 'old-images',
      policyName: 'Old images',
      action: 'delete',
      criterion: 'maxAge=30 days',
      trigger: 'manual',
      startedAt: '2026-11-17T10:00:00.000Z',
      endedAt: '2026-11-17T10:00:02.000Z',
      outcome: 'completed',
      outcomeDetail: null,
      filesRemoved: 12,
      bytesReleased: 5 * 1024 * 1024,
      errors: 0,
      filesSkipped: 0,
    },
    {
      id: 'r0',
      policyId: 'compact-old',
      policyName: 'Compact old images',
      action: 'compactLossless',
      criterion: 'maxAge=30 days',
      trigger: 'scheduled',
      startedAt: '2026-11-16T10:00:00.000Z',
      endedAt: '2026-11-16T10:05:00.000Z',
      outcome: 'completed',
      outcomeDetail: null,
      filesRemoved: 40,
      bytesReleased: 2 * 1024 * 1024,
      errors: 1,
      filesSkipped: 7,
    },
  ],
  total: 2,
  nextCursor: null,
};

export const SATELLITES = {
  profiles: [
    { profile: { id: 'goes-18', name: 'GOES-18' } },
    { profile: { id: 'goes-19', name: 'GOES-19' } },
  ],
} as never;

export const TYPES: RetentionProductTypes = {
  items: [
    { productType: 'image-abi', group: 'images', count: 120, bytes: 5_000_000, deliverable: true },
    { productType: 'lrit-image', group: 'images', count: 0, bytes: 0, deliverable: true },
    { productType: 'emwin-text', group: 'other', count: 40, bytes: 80_000, deliverable: true },
    { productType: 'unhandled-dcs', group: 'other', count: 3, bytes: 3_000, deliverable: true },
  ],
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
    getRetentionProductTypes: () => Promise.resolve(TYPES),
    getRetentionSatellites: () => Promise.resolve(SATELLITES),
    getRetentionRules: () => Promise.resolve({ rules: [{ id: 'fc', name: 'False colour' }] } as never),
  };
}

/**
 * The Retention Policies screen (task 339, until then the panel of Configuration → Storage), in the
 * list + detail style unless a test chooses another; it waits until the policies are read.
 */
async function show(api: RetentionApi, options: StyleOptions = {}) {
  const view = renderCollectionScreen(<RetentionPoliciesPage api={api} />, 'retention-policies', options);
  await waitFor(() => {
    // A style draws its surface once the policies are read; with none, the empty state stands alone.
    expect(document.querySelector('[data-style], .empty-state')).not.toBeNull();
  });
  return view;
}

/** The section the detail body draws. */
function detail() {
  const found = document.querySelector<HTMLElement>('.detail-body');
  if (found === null) throw new Error('detail');
  return found;
}

describe('retention api', () => {
  it('reads the shapes the server sends and refuses others', () => {
    expect(isRetentionStatus(STATUS)).toBe(true);
    expect(isRetentionPreview(PREVIEW)).toBe(true);
    expect(isRetentionRuns(RUNS)).toBe(true);
    expect(isRetentionPolicy({ ...POLICY, maxFiles: 3 })).toBe(false);
    // The shape before task 257 is not what the server sends any more.
    expect(isRetentionPolicy({ ...POLICY, satellites: undefined, satellite: 'goes-19' })).toBe(false);
    expect(isRetentionPolicy({ ...POLICY, maxAge: { value: 30, unit: 'years' } })).toBe(false);
    expect(isRetentionPolicy({ ...POLICY, schedule: { every: 30, unit: 'minutes' } })).toBe(true);
    expect(isRetentionPolicy({ ...POLICY, statuses: ['lost'] })).toBe(false);
    expect(isRetentionProductTypes(TYPES)).toBe(true);
    expect(isRetentionProductTypes({ items: [{ productType: 'x', group: 'weird', count: 0, bytes: 0, deliverable: true }] })).toBe(false);
    expect(isRetentionPolicy({ ...POLICY, area: 'tmp' })).toBe(false);
    expect(isRetentionPreview({ ...PREVIEW, count: -1 })).toBe(false);
    expect(isRetentionPolicy(COMPACTION)).toBe(true);
    expect(isRetentionPolicy({ ...COMPACTION, action: 'reduce' })).toBe(false);
    expect(isRetentionPreview(COMPACTION_PREVIEW)).toBe(true);
    expect(isRetentionPreview({ ...PREVIEW, estimate: { samples: 1 } })).toBe(false);
    expect(isRetentionPreview({ ...PREVIEW, estimate: undefined })).toBe(false);
    expect(isRetentionRuns({ ...RUNS, items: [{ ...RUNS.items[0], filesSkipped: undefined }] })).toBe(false);
  });

  it('sends the policy without its flag and the digest of the preview', async () => {
    const request = vi.fn(() => Promise.resolve(POLICY));
    const api = retentionApi({ request: request as never });
    await api.saveRetentionPolicy('old-images', {
      name: 'Old images',
      action: 'delete',
      area: 'products',
      satellites: ['goes-18', 'goes-19'],
      productTypes: ['image-abi'],
      statuses: ['incomplete'],
      criterion: 'maxFiles',
      limit: 10,
      schedule: { every: 30, unit: 'minutes' },
    });
    expect(request).toHaveBeenLastCalledWith('/api/v1/storage/retention/policies/old-images', expect.any(Function), {
      method: 'PUT',
      body: {
        name: 'Old images',
        action: 'delete',
        area: 'products',
        satellites: ['goes-18', 'goes-19'],
        productTypes: ['image-abi'],
        statuses: ['incomplete'],
        maxFiles: 10,
        schedule: { every: 30, unit: 'minutes' },
      },
    });
    await api.enableRetentionPolicy('old-images', 'd1');
    expect(request).toHaveBeenLastCalledWith('/api/v1/storage/retention/policies/old-images/enable', expect.any(Function), {
      method: 'POST',
      body: { digest: 'd1' },
    });
    // A compaction is saved with its own action.
    await api.saveRetentionPolicy('compact-old', {
      name: 'Compact old images',
      action: 'compactLossless',
      area: 'products',
      satellites: [],
      productTypes: ['image-abi'],
      statuses: [],
      criterion: 'maxAge',
      limit: 30,
      unit: 'days',
    });
    expect(request).toHaveBeenLastCalledWith('/api/v1/storage/retention/policies/compact-old', expect.any(Function), {
      method: 'PUT',
      body: {
        name: 'Compact old images',
        action: 'compactLossless',
        area: 'products',
        satellites: [],
        productTypes: ['image-abi'],
        statuses: [],
        maxAge: { value: 30, unit: 'days' },
      },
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
describe('the Retention Policies screen (the panel of Configuration → Storage until task 339)', () => {
  it('lists the policies with their target, criterion and flag, and the runs of each', async () => {
    await show(fakeApi(), { path: '/retention-policies/old-images' });
    // The satellite is named by its profile once the lists are loaded.
    expect((await screen.findAllByText('Received products · GOES-19 · any product type')).length).toBeGreaterThan(0);
    expect(within(detail()).getByText(/Checked every 1 hour/)).toBeTruthy();
    expect(within(detail()).getByText('the last 30 days')).toBeTruthy();
    expect(within(detail()).getByText('Disabled')).toBeTruthy();
    // A disabled policy cannot be run.
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /^Run now/ }).disabled).toBe(true);
    // The state of the retention service is above the list.
    expect(within(document.querySelector<HTMLElement>('.collection-toolbar') ?? document.body).getByText('Stopped')).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Runs' }));
    const events = within(detail());
    expect(events.getByText(/^Completed, started by Operator\./)).toBeTruthy();
    expect(events.getByText(/space released: 5 MiB/)).toBeTruthy();
    // The run of another policy is in that policy's section.
    expect(events.queryByText(/Compact \(lossless\)/)).toBeNull();
  });

  it('enables a policy only after showing its preview, with the digest of that preview', async () => {
    const api = fakeApi();
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: /^Enable/ }));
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
    fireEvent.click(screen.getByRole('button', { name: /^Enable/ }));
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
    // Enabled and not running: Available.
    expect(screen.getAllByText('Available').length).toBeGreaterThan(0);
    fireEvent.click(screen.getByRole('button', { name: /^Run now/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Run Old images now' });
    await within(dialog).findByText(/3 files, 3 MiB/);
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Delete these files now' }));
      await Promise.resolve();
    });
    expect(api.calls['run']).toHaveBeenCalledWith('old-images', 'd1');
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Disable' }));
      await Promise.resolve();
    });
    expect(api.calls['disable']).toHaveBeenCalledWith('old-images');
  });

  it('runs a reduction only after the typed word, and says it cannot be undone', async () => {
    const reducer = { ...POLICY, action: 'reduce' as const, enabled: true, scaleDivisor: 2 as const, encoding: 'jpeg' as const, quality: 85, maxAge: { value: 90, unit: 'days' as const } };
    const api = fakeApi({ ...STATUS, state: 'Available', policies: [reducer] });
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: /^Run now/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Run Old images now' });
    await within(dialog).findByText(/This cannot be undone/);
    expect(within(dialog).getByText(/resolution divided by 2 and JPEG quality 85/)).toBeInTheDocument();
    const confirm = within(dialog).getByRole<HTMLButtonElement>('button', { name: 'Reduce these images now' });
    expect(confirm.disabled).toBe(true);
    const word = within(dialog).getByLabelText('Confirmation word');
    fireEvent.change(word, { target: { value: 'reduc' } });
    expect(confirm.disabled).toBe(true);
    fireEvent.change(word, { target: { value: 'REDUCE' } });
    expect(confirm.disabled).toBe(false);
    await act(async () => {
      fireEvent.click(confirm);
      await Promise.resolve();
    });
    expect(api.calls['run']).toHaveBeenCalledWith('old-images', 'd1');
  });

  it('shows a policy whose run is in progress as Running, and no other run can start', async () => {
    const other = { ...POLICY, id: 'other', name: 'Other', enabled: true };
    await show(fakeApi({ ...STATUS, state: 'Running', runningPolicy: 'old-images', policies: [{ ...POLICY, enabled: true }, other] }), {
      path: '/retention-policies/other',
    });
    expect(screen.getAllByText('Running').length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: /^Run now/ })).toBeDisabled();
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
    await show(api);
    await screen.findByText('No retention policy: every received file is kept.');
    fireEvent.click(screen.getAllByRole('button', { name: 'Add policy' })[0] as HTMLElement);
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
      action: 'delete',
      area: 'products',
      satellites: [],
      productTypes: [],
      statuses: [],
      criterion: 'maxFiles',
      limit: 5,
      unit: 'days',
      schedule: { every: 1, unit: 'hours' },
    });
    expect(await within(dialog).findByText('The number is outside the accepted range ({minimum} to {maximum}).')).toBeTruthy();
  });

  it('opens a new policy once it is saved', async () => {
    const api = { ...fakeApi({ ...STATUS, policies: [] }) };
    const { router } = await show(api);
    await screen.findByText('No retention policy: every received file is kept.');
    fireEvent.click(screen.getAllByRole('button', { name: 'Add policy' })[0] as HTMLElement);
    const dialog = await screen.findByRole('dialog', { name: 'New retention policy' });
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'old-images' } });
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Old images' } });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/retention-policies/old-images');
    });
  });

  it('lists a compaction with its action and rule, and its runs with the files left as received', async () => {
    await show(fakeApi({ ...STATUS, policies: [POLICY, COMPACTION] }), { path: '/retention-policies/compact-old' });
    expect(screen.getAllByText('Compact (lossless)').length).toBeGreaterThan(0);
    expect(within(detail()).getByText('images older than 30 days')).toBeTruthy();
    fireEvent.click(screen.getByRole('tab', { name: 'Runs' }));
    // Files compacted, space saved, files left as received, errors.
    const run = within(detail()).getByText(/^Completed, started by Schedule\./);
    expect(run).toHaveTextContent('Rule: Compact (lossless) · maxAge=30 days');
    expect(run).toHaveTextContent('Files removed or compacted: 40; space released: 2 MiB; left as received: 7; errors: 1.');
  });

  it('shows the preview of a compaction with its estimate before it can be enabled or run', async () => {
    const api = {
      ...fakeApi({ ...STATUS, state: 'Available', policies: [{ ...COMPACTION, enabled: true }] }),
      previewRetentionPolicy: vi.fn(() => Promise.resolve(COMPACTION_PREVIEW)),
    };
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: /^Run now/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Run Compact old images now' });
    await within(dialog).findByText('These images will be stored again as lossless WebP');
    expect(within(dialog).getByText('3 images, 3 MiB (from the stored references), are selected now, oldest first.')).toBeTruthy();
    // The estimate says it is one and how it was made; nothing says "deleted".
    expect(within(dialog).getByText('Estimated saving: 732 KiB (estimate from 4 samples).')).toBeTruthy();
    expect(within(dialog).queryByText(/deleted permanently/)).toBeNull();
    // Each file shows its current size.
    expect(within(dialog).getAllByText('1 MiB').length).toBeGreaterThan(0);
    expect(await accessibilityViolations(document.body)).toEqual([]);
    expect(api.runRetentionPolicy).not.toHaveBeenCalled();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Compact these images now' }));
      await Promise.resolve();
    });
    expect(api.runRetentionPolicy).toHaveBeenCalledWith('compact-old', 'c1');
  });

  it('says when a compaction has no estimate and when it selects nothing', async () => {
    const none = { ...COMPACTION_PREVIEW, estimate: null };
    const api = { ...fakeApi({ ...STATUS, policies: [COMPACTION] }), previewRetentionPolicy: vi.fn(() => Promise.resolve(none)) };
    await show(api);
    fireEvent.click(screen.getByRole('button', { name: /^Enable/ }));
    const dialog = await screen.findByRole('dialog', { name: 'Enable Compact old images' });
    await within(dialog).findByText(/No estimate could be made/);
    expect(within(dialog).getByText(/compacts what it selects then/)).toBeTruthy();
  });

  it('offers a compaction in the editor with its area and rule fixed, and saves it', async () => {
    const save = vi.fn<RetentionApi['saveRetentionPolicy']>(() => Promise.resolve(COMPACTION));
    const api = { ...fakeApi({ ...STATUS, policies: [] }), saveRetentionPolicy: save };
    await show(api);
    await screen.findByText('No retention policy: every received file is kept.');
    fireEvent.click(screen.getAllByRole('button', { name: 'Add policy' })[0] as HTMLElement);
    const dialog = await screen.findByRole('dialog', { name: 'New retention policy' });
    const action = within(dialog).getByLabelText('Action');
    expect((action as HTMLSelectElement).value).toBe('delete');
    // A deletion can be by size or count; choosing the compaction fixes the area and the rule.
    fireEvent.change(within(dialog).getByLabelText('Criterion'), { target: { value: 'maxFiles' } });
    fireEvent.change(action, { target: { value: 'compactLossless' } });
    expect(within(dialog).getByLabelText<HTMLSelectElement>('Files').disabled).toBe(true);
    expect(within(dialog).getByLabelText<HTMLSelectElement>('Files').value).toBe('products');
    const criterion = within(dialog).getByLabelText<HTMLSelectElement>('Criterion');
    expect(criterion.disabled).toBe(true);
    expect(criterion.value).toBe('maxAge');
    // The status is a matter of deletion: a compaction does not offer it.
    expect(within(dialog).queryByRole('group', { name: /^Status/ })).toBeNull();
    expect(within(dialog).getByText(/Compact stores each received image again as lossless WebP/)).toBeTruthy();
    // Going back to a deletion releases both again.
    fireEvent.change(action, { target: { value: 'delete' } });
    expect(within(dialog).getByLabelText<HTMLSelectElement>('Files').disabled).toBe(false);
    expect(within(dialog).getByLabelText<HTMLSelectElement>('Criterion').disabled).toBe(false);
    fireEvent.change(action, { target: { value: 'compactLossless' } });
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'compact-old' } });
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Compact old images' } });
    fireEvent.change(within(dialog).getByLabelText(/^Maximum age/), { target: { value: '30' } });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(save).toHaveBeenCalledWith('compact-old', {
      name: 'Compact old images',
      action: 'compactLossless',
      area: 'products',
      satellites: [],
      productTypes: [],
      statuses: [],
      criterion: 'maxAge',
      limit: 30,
      unit: 'days',
      schedule: { every: 1, unit: 'hours' },
    });
  });

  it('selects the derived versions of one rule of the enhanced products (task 249)', async () => {
    const save = vi.fn<RetentionApi['saveRetentionPolicy']>((id) =>
      Promise.resolve({ id, name: 'Old FC', enabled: false, action: 'delete', area: 'derived', satellites: [], productTypes: [], statuses: [], rule: 'fc', maxAge: { value: 7, unit: 'days' }, digest: 'd' }),
    );
    const api = { ...fakeApi({ ...STATUS, policies: [] }), saveRetentionPolicy: save };
    await show(api);
    await screen.findByText('No retention policy: every received file is kept.');
    fireEvent.click(screen.getAllByRole('button', { name: 'Add policy' })[0] as HTMLElement);
    const dialog = await screen.findByRole('dialog', { name: 'New retention policy' });
    // The rule only selects derived versions: the field appears with that area.
    expect(within(dialog).queryByLabelText(/Rule of the enhanced products/)).toBeNull();
    fireEvent.change(within(dialog).getByLabelText('Files'), { target: { value: 'derived' } });
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'old-fc' } });
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Old FC' } });
    // The rule is chosen from the rules of the enhanced products, never typed.
    await within(dialog).findByRole('option', { name: 'False colour' });
    fireEvent.change(within(dialog).getByLabelText(/Rule of the enhanced products/), { target: { value: 'fc' } });
    fireEvent.change(within(dialog).getByLabelText(/^Maximum age/), { target: { value: '7' } });
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(save).toHaveBeenCalledWith('old-fc', {
      name: 'Old FC',
      action: 'delete',
      area: 'derived',
      satellites: [],
      productTypes: [],
      statuses: [],
      rule: 'fc',
      criterion: 'maxAge',
      limit: 7,
      unit: 'days',
      schedule: { every: 1, unit: 'hours' },
    });
  });

  it('removes a policy after a confirmation that says no file is deleted, and returns to the list', async () => {
    const api = fakeApi();
    const { router } = await show(api, { path: '/retention-policies/old-images' });
    fireEvent.click(screen.getByRole('button', { name: 'Remove' }));
    const dialog = await screen.findByRole('dialog', { name: 'Remove the policy?' });
    expect(within(dialog).getByText('The policy Old images is removed; no file is deleted.')).toBeTruthy();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Delete' }));
      await Promise.resolve();
    });
    expect(api.calls['remove']).toHaveBeenCalledWith('old-images');
    await waitFor(() => {
      expect(router.state.location.pathname).toBe('/retention-policies');
    });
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
      renderCollectionScreen(<RetentionPoliciesPage />, 'retention-policies');
      await screen.findByText('No retention policy: every received file is kept.');
      await act(async () => {
        await new Promise((resolve) => setTimeout(resolve, 50));
      });
      // The state, the runs, and the three lists of the editor (satellites, product types, rules).
      expect(fetch).toHaveBeenCalledTimes(5);
    } finally {
      vi.unstubAllGlobals();
    }
  });

  it('is operable from the keyboard and has no accessibility violation in either theme', async () => {
    for (const theme of ['light', 'dark'] as const) {
      document.documentElement.dataset.theme = theme;
      const view = await show(fakeApi());
      await screen.findAllByText('Received products · GOES-19 · any product type');
      expect(await accessibilityViolations(document.body), theme).toEqual([]);
      view.unmount();
    }
    delete document.documentElement.dataset.theme;
    await show(fakeApi());
    const enable = screen.getByRole('button', { name: /^Enable/ });
    enable.focus();
    expect(document.activeElement).toBe(enable);
    fireEvent.click(enable);
    const dialog = await screen.findByRole('dialog', { name: 'Enable Old images' });
    expect(dialog.contains(document.activeElement)).toBe(true);
  });
});

describe('retention permissions', () => {
  it('shows the policies without the operate buttons to a user without storage.manage and retention.run', async () => {
    const api = fakeApi();
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['config.view'])}>
        <RetentionPoliciesPage api={api} />
      </PermissionsProvider>,
      'retention-policies',
      { path: '/retention-policies/old-images/settings' },
    );
    expect(await screen.findByText('Changing a policy needs the permission to manage the storage.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Add policy' })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Run now/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /^Enable/ })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Remove' })).toBeNull();
    expect(screen.queryByRole('button', { name: 'Save' })).toBeNull();
    expect(screen.getByRole('button', { name: 'Refresh' })).toBeInTheDocument();
  });

  it('shows them to a user who holds the permissions', async () => {
    const api = fakeApi();
    renderCollectionScreen(
      <PermissionsProvider granted={new Set(['config.view', 'storage.manage', 'retention.run'])}>
        <RetentionPoliciesPage api={api} />
      </PermissionsProvider>,
      'retention-policies',
    );
    expect((await screen.findAllByRole('button', { name: 'Add policy' })).length).toBeGreaterThan(0);
    expect(screen.getByRole('button', { name: /^Run now/ })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Remove' })).toBeInTheDocument();
  });
});
