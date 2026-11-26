// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { ApiClientError } from '../../api/errors';
import type { RetentionApi, RetentionPolicy } from '../../api/retention';
import { CATALOGS } from '../../i18n/catalog';
import { accessibilityViolations } from '../../test/axe';
import { renderCollectionScreen, type StyleOptions } from '../../test/collection';
import { fakeRetention, policyOf, runOf } from '../configuration/retentionFakes';
import { RetentionPoliciesPage } from './RetentionPoliciesPage';

const OLD = policyOf('old-images', { name: 'Old images', maxAge: { value: 30, unit: 'days' } });
const TEXT = policyOf('text', { name: 'Text files', enabled: true, productTypes: ['emwin-text'], maxAge: undefined, maxFiles: 100 });

function harness(policies: readonly RetentionPolicy[] = [OLD, TEXT]) {
  const api = fakeRetention(policies);
  return {
    ...api,
    getRetentionRuns: () => Promise.resolve({ items: [runOf('old-images')], total: 1, nextCursor: null }),
    getRetentionRules: () => Promise.resolve({ rules: [{ id: 'fc', name: 'False colour' }] } as never),
  } satisfies RetentionApi & { readonly spies: typeof api.spies };
}

async function show(api: RetentionApi, options: StyleOptions = {}) {
  const view = renderCollectionScreen(<RetentionPoliciesPage api={api} />, 'retention-policies', options);
  await waitFor(() => {
    expect(document.querySelector('[data-style], .empty-state')).not.toBeNull();
  });
  return view;
}

/** Opens every group of a Settings section drawn with groups that open and close. */
function openGroups() {
  for (const toggle of document.querySelectorAll<HTMLButtonElement>('.detail-group-toggle[aria-expanded="false"]')) fireEvent.click(toggle);
}

/** The draft the editor makes of `OLD` with nothing changed. */
const OLD_DRAFT = {
  name: 'Old images',
  action: 'delete',
  area: 'products',
  satellites: [],
  productTypes: [],
  statuses: [],
  criterion: 'maxAge',
  limit: 30,
  unit: 'days',
  schedule: { every: 1, unit: 'hours' },
} as const;

describe('the layout styles (task 339)', () => {
  it.each(['list-detail', 'table-panel', 'item-page', 'levels'] as const)('lists, opens, enables through the preview and changes a policy in the %s style', async (style) => {
    const api = harness();
    const list = await show(api, { style });
    expect(document.querySelector(`[data-style="${style}"]`)).not.toBeNull();
    for (const name of ['Old images', 'Text files']) expect(screen.getAllByText(name).length).toBeGreaterThan(0);
    // The states: a disabled policy is Stopped, an enabled one Available.
    expect(screen.getAllByText('Stopped').length).toBeGreaterThan(0);
    expect(screen.getAllByText('Available').length).toBeGreaterThan(0);
    expect(screen.getAllByRole('button', { name: /Add policy/ }).length).toBeGreaterThan(0);
    list.unmount();

    // Enable only through the preview of what it would delete.
    const item = await show(api, { style, path: '/retention-policies/old-images' });
    fireEvent.click(screen.getByRole('button', { name: /^Enable/ }));
    const preview = await screen.findByRole('dialog', { name: 'Enable Old images' });
    expect((await within(preview).findAllByText(/43 files/)).length).toBeGreaterThan(0);
    fireEvent.click(within(preview).getByRole('button', { name: 'Cancel' }));
    expect(api.spies['enable']).not.toHaveBeenCalled();
    item.unmount();

    // The Settings section saves this policy alone, disabled.
    const settings = await show(api, { style, path: '/retention-policies/old-images/settings' });
    if (style === 'levels') fireEvent.click(screen.getByRole('button', { name: /^Policy/ }));
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/ }), { target: { value: 'Older images' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(api.spies['save']).toHaveBeenLastCalledWith('old-images', { ...OLD_DRAFT, name: 'Older images' });
    await screen.findByText('The policy was saved.');
    settings.unmount();

    // The Runs section lists the runs of this policy.
    await show(api, { style, path: '/retention-policies/old-images/runs' });
    expect(await screen.findByText(/^Completed, started by Operator\./)).toBeInTheDocument();
  });

  it('keeps the address of a policy and its section', async () => {
    const { router } = await show(harness(), { path: '/retention-policies/text/runs' });
    expect(router.state.location.pathname).toBe('/retention-policies/text/runs');
    expect(screen.getByRole('tab', { name: 'Runs', selected: true })).toBeInTheDocument();
    expect(screen.getByText('This policy has not run among the latest runs of the station.')).toBeInTheDocument();
  });

  it('shows the not found state for an unknown policy', async () => {
    await show(harness(), { path: '/retention-policies/nothing' });
    expect(screen.getByText('Nothing named “nothing” is listed here.')).toBeInTheDocument();
  });
});

describe('the Settings section of a policy', () => {
  it('offers the fields of the editor in groups, with the sets as checkboxes and only numbers typed', async () => {
    await show(harness(), { path: '/retention-policies/text/settings' });
    for (const group of ['Policy', 'Files it acts on', 'Limit', 'Schedule']) {
      expect(screen.getByRole('button', { name: group })).toBeInTheDocument();
    }
    openGroups();
    // The identifier is a fact; the sets are lists with All.
    expect(screen.queryByRole('textbox', { name: /^Identifier/ })).toBeNull();
    const types = await screen.findByRole('group', { name: /^Product types/ });
    expect(within(types).getByRole('checkbox', { name: 'All types' })).not.toBeChecked();
    expect(within(types).getByRole('checkbox', { name: /EMWIN text.*40 files stored/ })).toBeChecked();
    expect(within(screen.getByRole('group', { name: /^Satellites/ })).getByRole('checkbox', { name: 'All satellites' })).toBeChecked();
    expect(screen.getByRole('group', { name: /^Status/ })).toBeInTheDocument();
    // The number of the criterion in effect, and no other.
    expect(screen.getByLabelText(/^Maximum number of files/)).toHaveValue('100');
    expect(screen.queryByLabelText(/^Maximum age/)).toBeNull();
    expect(screen.queryByLabelText(/^Maximum total size/)).toBeNull();
    // The rule of the enhanced products is a matter of derived versions.
    expect(screen.queryByLabelText(/Rule of the enhanced products/)).toBeNull();
    fireEvent.change(screen.getByLabelText('Files'), { target: { value: 'derived' } });
    expect(screen.getByLabelText(/Rule of the enhanced products/)).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('saves the sets and a new criterion, and a change that comes back to the stored set is no change', async () => {
    const api = harness();
    await show(api, { path: '/retention-policies/old-images/settings' });
    openGroups();
    const goes = await screen.findByRole('checkbox', { name: 'GOES-19' });
    fireEvent.click(goes);
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(goes);
    expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    fireEvent.click(goes);
    fireEvent.click(screen.getByRole('checkbox', { name: 'GOES-18' }));
    fireEvent.click(screen.getByRole('checkbox', { name: 'incomplete' }));
    fireEvent.change(screen.getByLabelText('Criterion'), { target: { value: 'maxTotalMib' } });
    fireEvent.change(screen.getByLabelText(/^Maximum total size/), { target: { value: '2' } });
    fireEvent.change(screen.getByLabelText('Size unit'), { target: { value: 'GiB' } });
    fireEvent.change(screen.getByLabelText(/^Check every/), { target: { value: '30' } });
    fireEvent.change(screen.getByLabelText('Check period'), { target: { value: 'minutes' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(api.spies['save']).toHaveBeenCalledWith('old-images', {
      ...OLD_DRAFT,
      satellites: ['goes-18', 'goes-19'],
      statuses: ['incomplete'],
      criterion: 'maxTotalMib',
      limit: 2_048,
      schedule: { every: 30, unit: 'minutes' },
    });
  });

  it('turns a deletion into a compaction as the editor does: by age, on the received products, with no status', async () => {
    const api = harness([policyOf('cap', { name: 'Cap', area: 'derived', rule: 'fc', statuses: ['complete'], maxAge: undefined, maxFiles: 10 })]);
    await show(api, { path: '/retention-policies/cap/settings' });
    openGroups();
    expect(screen.getByLabelText(/^Maximum number of files/)).toBeInTheDocument();
    fireEvent.change(screen.getByLabelText('Action'), { target: { value: 'compactLossless' } });
    // A compaction has no area, status, criterion or rule to choose; its number is an age.
    expect(screen.queryByLabelText('Files')).toBeNull();
    expect(screen.queryByRole('group', { name: /^Status/ })).toBeNull();
    expect(screen.queryByLabelText('Criterion')).toBeNull();
    expect(screen.queryByLabelText(/Rule of the enhanced products/)).toBeNull();
    expect(screen.queryByLabelText(/^Maximum number of files/)).toBeNull();
    fireEvent.change(screen.getByLabelText(/^Maximum age/), { target: { value: '60' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(api.spies['save']).toHaveBeenCalledWith('cap', {
      name: 'Cap',
      action: 'compactLossless',
      area: 'products',
      satellites: [],
      productTypes: [],
      statuses: [],
      criterion: 'maxAge',
      limit: 60,
      unit: 'days',
      schedule: { every: 1, unit: 'hours' },
    });
  });

  it('refuses a number out of range before sending, and shows the problems of the server at their field', async () => {
    const api = harness();
    const first = await show(api, { path: '/retention-policies/old-images/settings' });
    openGroups();
    fireEvent.change(screen.getByLabelText(/^Maximum age/), { target: { value: '3' } });
    fireEvent.change(screen.getByLabelText('Age unit'), { target: { value: 'minutes' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(screen.getByText('The age must be between 5 minutes and 100 years.')).toBeInTheDocument();
    expect(api.spies['save']).not.toHaveBeenCalled();

    const refusing = {
      ...api,
      saveRetentionPolicy: () =>
        Promise.reject(
          new ApiClientError({
            kind: 'api',
            code: 'config.validation_failed',
            message: 'The configuration is not valid.',
            status: 400,
            fields: [{ field: 'storage.retentionPolicies.old-images.schedule.every', code: 'config.out_of_range', message: 'out of range' }],
          }),
        ),
    };
    first.unmount();
    await show(refusing, { path: '/retention-policies/old-images/settings' });
    openGroups();
    fireEvent.change(screen.getByLabelText(/^Check every/), { target: { value: '9' } });
    await act(async () => {
      fireEvent.click(screen.getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    const every = await screen.findByText('The number is outside the accepted range ({minimum} to {maximum}).');
    expect(every.closest('[data-option]')).toHaveAttribute('data-option', 'storage.retentionPolicies.old-images.schedule');
  });

  it('asks before leaving a policy with unsaved changes', async () => {
    const { router } = await show(harness(), { path: '/retention-policies/old-images/settings' });
    fireEvent.change(screen.getByRole('textbox', { name: /^Name/ }), { target: { value: 'Changed' } });
    fireEvent.click(screen.getByRole('tab', { name: 'Overview' }));
    const ask = await screen.findByRole('dialog', { name: 'Leave without saving?' });
    fireEvent.click(within(ask).getByRole('button', { name: 'Stay' }));
    expect(router.state.location.pathname).toBe('/retention-policies/old-images/settings');
  });
});

describe('both languages', () => {
  it('shows the Brazilian Portuguese texts of the screen', async () => {
    await show(harness(), { path: '/retention-policies/old-images/settings', language: 'pt-BR' });
    expect(screen.getByRole('tab', { name: 'Configurações' })).toBeInTheDocument();
    expect(screen.getByRole('tab', { name: 'Execuções' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Arquivos sobre os quais age' })).toBeInTheDocument();
  });

  it('has the same keys of the screen in both languages', () => {
    const keys = (language: 'en' | 'pt-BR') => [...CATALOGS[language].keys()].filter((key) => key.startsWith('retentionPolicies.')).sort();
    expect(keys('pt-BR')).toEqual(keys('en'));
    expect(keys('en').length).toBeGreaterThan(10);
  });
});
