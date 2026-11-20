// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import type { RetentionApi } from '../../api/retention';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { RetentionPanel } from './RetentionPanel';
import { fakeRetention, policyOf } from './retentionFakes';

async function openEditor(api: RetentionApi) {
  render(
    <TestProviders>
      <RetentionPanel api={api} />
    </TestProviders>,
  );
  await screen.findByRole('table', { name: 'Retention policies' }).catch(() => screen.findByText('No retention policy: every received file is kept.'));
  fireEvent.click(screen.getByRole('button', { name: 'Add policy' }));
  const dialog = await screen.findByRole('dialog', { name: 'New retention policy' });
  // The lists arrive after the editor opens.
  await within(dialog).findByRole('checkbox', { name: 'GOES-19' });
  await within(dialog).findByRole('checkbox', { name: /EMWIN text/ });
  return dialog;
}

const check = (dialog: HTMLElement, name: string | RegExp) => {
  fireEvent.click(within(dialog).getByRole('checkbox', { name }));
};

describe('the retention policy form (task 257)', () => {
  it('offers every choice as a list or a drop-down with All, and types only numbers', async () => {
    const dialog = await openEditor(fakeRetention());
    // Satellites: from the profiles, with All, checked while nothing is chosen.
    const satellites = within(dialog).getByRole('group', { name: /^Satellites/ });
    expect(within(satellites).getByRole('checkbox', { name: 'All satellites' })).toBeChecked();
    expect(within(satellites).getAllByRole('checkbox').map((box) => box.getAttribute('aria-label') ?? box.parentElement?.textContent)).toEqual([
      'All satellites',
      'GOES-18',
      'GOES-19',
    ]);
    // Product types: the types of the store and of the receiver, grouped, with the files stored.
    const types = within(dialog).getByRole('group', { name: /^Product types/ });
    expect(within(types).getByRole('checkbox', { name: 'All types' })).toBeChecked();
    const images = within(types).getByRole('group', { name: 'Images' });
    expect(within(images).getByRole('checkbox', { name: /ABI images.*120 files stored/ })).toBeInTheDocument();
    expect(within(images).getByRole('checkbox', { name: /Original image files/ })).toBeInTheDocument();
    const other = within(types).getByRole('group', { name: 'Other files' });
    expect(within(other).getByRole('checkbox', { name: /EMWIN text.*40 files stored/ })).toBeInTheDocument();
    expect(within(other).getByRole('checkbox', { name: /DCS.*3 files stored/ })).toBeInTheDocument();
    // A type that cannot exist is never offered.
    expect(within(types).queryByRole('checkbox', { name: /unknown/i })).toBeNull();
    const statuses = within(dialog).getByRole('group', { name: /^Status/ });
    expect(within(statuses).getByRole('checkbox', { name: 'Any status' })).toBeChecked();
    expect(within(statuses).getByRole('checkbox', { name: 'complete' })).not.toBeChecked();
    // The drop-downs.
    for (const label of ['Action', 'Files', 'Criterion', 'Age unit', 'Check period']) {
      expect(within(dialog).getByLabelText(label).tagName).toBe('SELECT');
    }
    // The only text boxes are the identifier, the name and numbers.
    const typed = within(dialog)
      .getAllByRole('textbox')
      .map((box) => (box as HTMLInputElement).getAttribute('inputmode') ?? (box.id === '' ? '' : 'text'));
    expect(typed.filter((mode) => mode !== 'numeric')).toHaveLength(2);
    expect(within(dialog).getByLabelText(/^Maximum age/)).toHaveAttribute('inputmode', 'numeric');
    expect(within(dialog).getByLabelText(/^Check every/)).toHaveAttribute('inputmode', 'numeric');
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('chooses several satellites and types, an age in hours and a schedule, says it in words, and saves it', async () => {
    const api = fakeRetention();
    const dialog = await openEditor(api);
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'text-and-dcs' } });
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Text and DCS' } });
    check(dialog, 'GOES-19');
    check(dialog, 'GOES-18');
    // Choosing a value clears All.
    expect(within(dialog).getByRole('checkbox', { name: 'All satellites' })).not.toBeChecked();
    check(dialog, /EMWIN text/);
    check(dialog, /DCS/);
    fireEvent.change(within(dialog).getByLabelText(/^Maximum age/), { target: { value: '12' } });
    fireEvent.change(within(dialog).getByLabelText('Age unit'), { target: { value: 'hours' } });
    // The sentence under the form restates the policy.
    expect(
      within(dialog).getByText('Delete received files of GOES-19 and GOES-18, types EMWIN text and DCS, older than 12 hours, checked every 1 hour.'),
    ).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText(/^Check every/), { target: { value: '30' } });
    fireEvent.change(within(dialog).getByLabelText('Check period'), { target: { value: 'minutes' } });
    expect(within(dialog).getByText(/checked every 30 minutes\./)).toBeInTheDocument();
    await act(async () => {
      fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
      await Promise.resolve();
    });
    expect(api.spies['save']).toHaveBeenCalledWith('text-and-dcs', {
      name: 'Text and DCS',
      action: 'delete',
      area: 'products',
      satellites: ['goes-19', 'goes-18'],
      productTypes: ['emwin-text', 'unhandled-dcs'],
      statuses: [],
      criterion: 'maxAge',
      limit: 12,
      unit: 'hours',
      schedule: { every: 30, unit: 'minutes' },
    });
  });

  it('brings All back when the last choice is cleared, and All cannot be switched off by itself', async () => {
    const dialog = await openEditor(fakeRetention());
    const all = within(dialog).getByRole('checkbox', { name: 'All types' });
    expect(all).toBeDisabled();
    check(dialog, /EMWIN text/);
    expect(all).not.toBeChecked();
    expect(all).toBeEnabled();
    check(dialog, /EMWIN text/);
    expect(all).toBeChecked();
    check(dialog, /EMWIN text/);
    fireEvent.click(all);
    expect(all).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /EMWIN text/ })).not.toBeChecked();
  });

  it('selects the status, and a compaction offers none', async () => {
    const api = fakeRetention();
    const dialog = await openEditor(api);
    check(dialog, 'incomplete');
    expect(within(dialog).getByText(/, only incomplete, older than 30 days/)).toBeInTheDocument();
    fireEvent.change(within(dialog).getByLabelText('Action'), { target: { value: 'compactLossless' } });
    expect(within(dialog).queryByRole('group', { name: /^Status/ })).toBeNull();
    fireEvent.change(within(dialog).getByLabelText('Action'), { target: { value: 'delete' } });
    // The choice was dropped with the compaction, never sent with it.
    expect(within(dialog).getByRole('checkbox', { name: 'Any status' })).toBeChecked();
  });

  it('shows the sets of a stored policy, keeps a satellite no profile describes, and sizes in GiB', async () => {
    const policy = policyOf('keep', {
      name: 'Keep',
      satellites: ['goes-19', 'goes-99'],
      productTypes: ['emwin-text'],
      maxAge: undefined,
      maxTotalMib: 20_480,
      schedule: { every: 2, unit: 'days' },
    });
    render(
      <TestProviders>
        <RetentionPanel api={fakeRetention([policy])} />
      </TestProviders>,
    );
    await screen.findByRole('table', { name: 'Retention policies' });
    fireEvent.click(screen.getByRole('button', { name: 'Edit the policy Keep' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit retention policy' });
    await within(dialog).findByRole('checkbox', { name: 'GOES-19' });
    expect(within(dialog).getByRole('checkbox', { name: 'GOES-19' })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: 'goes-99' })).toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: 'GOES-18' })).not.toBeChecked();
    expect(within(dialog).getByRole('checkbox', { name: /EMWIN text/ })).toBeChecked();
    expect(within(dialog).getByLabelText(/^Maximum total size/)).toHaveValue('20');
    expect(within(dialog).getByLabelText('Size unit')).toHaveValue('GiB');
    expect(within(dialog).getByLabelText(/^Check every/)).toHaveValue('2');
    expect(within(dialog).getByLabelText('Check period')).toHaveValue('days');
    expect(
      within(dialog).getByText('Delete received files of GOES-19 and goes-99, types EMWIN text, beyond the newest 20 GiB, checked every 2 days.'),
    ).toBeInTheDocument();
  });

  it('says when the lists cannot be loaded and still lets a stored choice be seen', async () => {
    const api = { ...fakeRetention([policyOf('p', { name: 'P', productTypes: ['emwin-text'] })]), getRetentionProductTypes: () => Promise.reject(new Error('down')) };
    render(
      <TestProviders>
        <RetentionPanel api={api} />
      </TestProviders>,
    );
    await screen.findByRole('table', { name: 'Retention policies' });
    fireEvent.click(screen.getByRole('button', { name: 'Edit the policy P' }));
    const dialog = await screen.findByRole('dialog', { name: 'Edit retention policy' });
    await within(dialog).findByText('The lists could not be loaded');
    // The type the policy names is kept (as stored) and can be cleared.
    expect(within(dialog).getByRole('checkbox', { name: /^EMWIN text/ })).toBeChecked();
  });

  it('refuses a number out of range before sending, at its field', async () => {
    const api = fakeRetention();
    const dialog = await openEditor(api);
    fireEvent.change(within(dialog).getByLabelText(/Identifier/), { target: { value: 'quick' } });
    fireEvent.change(within(dialog).getByLabelText(/^Name/), { target: { value: 'Quick' } });
    fireEvent.change(within(dialog).getByLabelText(/^Maximum age/), { target: { value: '3' } });
    fireEvent.change(within(dialog).getByLabelText('Age unit'), { target: { value: 'minutes' } });
    fireEvent.change(within(dialog).getByLabelText(/^Check every/), { target: { value: '2' } });
    fireEvent.change(within(dialog).getByLabelText('Check period'), { target: { value: 'minutes' } });
    fireEvent.click(within(dialog).getByRole('button', { name: 'Save' }));
    expect(await within(dialog).findByText('The age must be between 5 minutes and 100 years.')).toBeInTheDocument();
    expect(within(dialog).getByText(/the schedule is between 5 minutes and 52 weeks/)).toBeInTheDocument();
    expect(api.spies['save']).not.toHaveBeenCalled();
  });
});
