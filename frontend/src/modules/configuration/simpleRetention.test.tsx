// SPDX-License-Identifier: GPL-3.0-or-later

import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { describe, expect, it } from 'vitest';

import { PermissionsProvider } from '../../app/permissions';
import { ApiClientError } from '../../api/errors';
import type { RetentionApi } from '../../api/retention';
import { accessibilityViolations } from '../../test/axe';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { fakeRetention, policyOf } from './retentionFakes';
import { SIMPLE_POLICY_IDS, SimpleRetentionPanel } from './SimpleRetentionPanel';

async function show(api: RetentionApi, props: { keepOnlyImages?: boolean } = {}) {
  render(
    <TestProviders>
      <SimpleRetentionPanel api={api} pollMs={0} {...props} />
    </TestProviders>,
  );
  await screen.findByRole('switch', { name: 'Delete files that are not images' });
  // The lists of product types arrive after the choices.
  await waitFor(() => {
    expect(screen.getByRole('switch', { name: 'Delete files that are not images' })).toBeEnabled();
  });
}

const flush = () =>
  act(async () => {
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

describe('the Simple retention choices (task 257)', () => {
  it('lists the ready choices, all off, with no typing but a number', async () => {
    const api = fakeRetention();
    await show(api);
    for (const name of [
      'Delete files that are not images',
      'Delete incomplete images',
      'Delete received images older than',
      'Keep at most',
    ]) {
      expect(screen.getByRole('switch', { name })).not.toBeChecked();
    }
    // The help says how many kinds of file it covers.
    expect(screen.getByRole('switch', { name: 'Delete files that are not images' })).toHaveAccessibleDescription(
      /Removes the stored files of 2 kinds that are not images/,
    );
    const typed = screen.getAllByRole('textbox');
    expect(typed).toHaveLength(2);
    for (const box of typed) expect(box).toHaveAttribute('inputmode', 'numeric');
    expect(screen.getByLabelText<HTMLSelectElement>('Days or weeks').tagName).toBe('SELECT');
    // Nothing is saved, previewed or deleted by looking.
    expect(api.spies['save']).not.toHaveBeenCalled();
    expect(api.spies['preview']).not.toHaveBeenCalled();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('saves the choice as an ordinary policy, disabled, and shows what it would delete before anything is deleted', async () => {
    const api = fakeRetention([], 43);
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete files that are not images' }));
    expect(await screen.findByText('This would delete 43 files (84 KiB).')).toBeInTheDocument();
    // A policy of the types that are not images, any age (the shortest the server accepts), saved by the id of the choice.
    expect(api.spies['save']).toHaveBeenCalledWith(SIMPLE_POLICY_IDS.nonImages, {
      name: 'Delete files that are not images',
      action: 'delete',
      area: 'products',
      satellites: [],
      productTypes: ['emwin-text', 'unhandled-dcs'],
      statuses: [],
      criterion: 'maxAge',
      limit: 5,
      unit: 'minutes',
      schedule: null,
    });
    expect(api.spies['preview']).toHaveBeenCalledWith('simple-non-images', 1);
    // Nothing is enabled or deleted before the confirmation.
    expect(api.spies['enable']).not.toHaveBeenCalled();
    expect(api.spies['run']).not.toHaveBeenCalled();
    expect(screen.getByRole('button', { name: 'Delete now' })).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Keep deleting automatically' })).toBeInTheDocument();
    expect(await accessibilityViolations(document.body)).toEqual([]);
  });

  it('cancelling leaves the policy saved and disabled, and deletes nothing', async () => {
    const api = fakeRetention([], 43);
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete files that are not images' }));
    await screen.findByText('This would delete 43 files (84 KiB).');
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(screen.queryByText('This would delete 43 files (84 KiB).')).toBeNull();
    expect(api.spies['enable']).not.toHaveBeenCalled();
    expect(api.spies['run']).not.toHaveBeenCalled();
    expect(screen.getByRole('switch', { name: 'Delete files that are not images' })).not.toBeChecked();
  });

  it('Keep deleting automatically enables with the digest of the preview and applies it now', async () => {
    const api = fakeRetention([], 43);
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete files that are not images' }));
    await screen.findByText('This would delete 43 files (84 KiB).');
    fireEvent.click(screen.getByRole('button', { name: 'Keep deleting automatically' }));
    await waitFor(() => {
      expect(api.spies['run']).toHaveBeenCalledWith('simple-non-images', 'digest-simple-non-images');
    });
    expect(api.spies['enable']).toHaveBeenCalledWith('simple-non-images', 'digest-simple-non-images');
    await flush();
    expect(api.spies['disable']).not.toHaveBeenCalled();
    // It stays on, and says so.
    expect(await screen.findByRole('switch', { name: 'Delete files that are not images' })).toBeChecked();
    expect(screen.getByText('On: checked every hour. Switch it off to change it.')).toBeInTheDocument();
  });

  it('Delete now enables, runs, waits for the run to end and switches the choice off again', async () => {
    const api = fakeRetention([], 43);
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete files that are not images' }));
    await screen.findByText('This would delete 43 files (84 KiB).');
    fireEvent.click(screen.getByRole('button', { name: 'Delete now' }));
    await waitFor(() => {
      expect(api.spies['disable']).toHaveBeenCalledWith('simple-non-images');
    });
    expect(api.spies['enable']).toHaveBeenCalledWith('simple-non-images', 'digest-simple-non-images');
    expect(api.spies['run']).toHaveBeenCalledWith('simple-non-images', 'digest-simple-non-images');
    // Enable, then run, then disable: in this order.
    const order = [api.spies['enable'], api.spies['run'], api.spies['disable']].map((spy) => spy?.mock.invocationCallOrder[0] ?? 0);
    expect(order).toEqual([...order].sort((a, b) => a - b));
    expect(await screen.findByText('Deleted 43 files (84 KiB).')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Delete files that are not images' })).not.toBeChecked();
  });

  it('offers only the automatic choice when there is nothing to delete now', async () => {
    const api = fakeRetention([], 0);
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete incomplete images' }));
    expect(await screen.findByText('There is nothing to delete now.')).toBeInTheDocument();
    expect(screen.queryByRole('button', { name: 'Delete now' })).toBeNull();
    fireEvent.click(screen.getByRole('button', { name: 'Keep deleting automatically' }));
    await waitFor(() => {
      expect(api.spies['enable']).toHaveBeenCalled();
    });
    // Nothing to delete: no run is asked for.
    expect(api.spies['run']).not.toHaveBeenCalled();
  });

  it('deletes the incomplete images by status and the old ones by age in days or weeks, and caps the size in GiB', async () => {
    const api = fakeRetention([], 3);
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete incomplete images' }));
    await screen.findByText(/^This would delete 3 files \(/);
    expect(api.spies['save']).toHaveBeenLastCalledWith(
      'simple-incomplete-images',
      expect.objectContaining({ statuses: ['incomplete'], productTypes: ['image-abi', 'lrit-image'], criterion: 'maxAge' }),
    );
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    fireEvent.change(screen.getByLabelText('Number of days or weeks'), { target: { value: '2' } });
    fireEvent.change(screen.getByLabelText('Days or weeks'), { target: { value: 'weeks' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Delete received images older than' }));
    await screen.findByText(/^This would delete 3 files \(/);
    expect(api.spies['save']).toHaveBeenLastCalledWith(
      'simple-old-images',
      expect.objectContaining({ productTypes: ['image-abi', 'lrit-image'], criterion: 'maxAge', limit: 2, unit: 'weeks' }),
    );
    fireEvent.click(screen.getByRole('button', { name: 'Cancel' }));

    fireEvent.change(screen.getByLabelText('Number of GiB'), { target: { value: '50' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Keep at most' }));
    await screen.findByText(/^This would delete 3 files \(/);
    expect(api.spies['save']).toHaveBeenLastCalledWith(
      'simple-size-cap',
      expect.objectContaining({ productTypes: [], criterion: 'maxTotalMib', limit: 51_200 }),
    );
  });

  it('refuses a number that is not a whole number before saving anything', async () => {
    const api = fakeRetention();
    await show(api);
    fireEvent.change(screen.getByLabelText('Number of GiB'), { target: { value: 'ten' } });
    fireEvent.click(screen.getByRole('switch', { name: 'Keep at most' }));
    expect(await screen.findByText('Enter a whole number of at least 1.')).toBeInTheDocument();
    expect(api.spies['save']).not.toHaveBeenCalled();
  });

  it('shows a choice that is on, locks its numbers and switches it off with a request', async () => {
    const api = fakeRetention([policyOf('simple-old-images', { enabled: true, maxAge: { value: 3, unit: 'weeks' } })]);
    await show(api);
    const toggle = screen.getByRole('switch', { name: 'Delete received images older than' });
    expect(toggle).toBeChecked();
    expect(screen.getByLabelText('Number of days or weeks')).toBeDisabled();
    expect(screen.getByLabelText('Number of days or weeks')).toHaveValue('3');
    expect(screen.getByLabelText('Days or weeks')).toHaveValue('weeks');
    fireEvent.click(toggle);
    await waitFor(() => {
      expect(api.spies['disable']).toHaveBeenCalledWith('simple-old-images');
    });
    expect(api.spies['run']).not.toHaveBeenCalled();
  });

  it('shows the problem the server reports and changes nothing', async () => {
    const refused = new ApiClientError({ kind: 'api', code: 'config.validation_failed', message: 'Another policy selects the same files.', status: 400 });
    const api = { ...fakeRetention(), saveRetentionPolicy: () => Promise.reject(refused) };
    await show(api);
    fireEvent.click(screen.getByRole('switch', { name: 'Delete incomplete images' }));
    expect(await screen.findByText('Another policy selects the same files.')).toBeInTheDocument();
    expect(screen.getByRole('switch', { name: 'Delete incomplete images' })).not.toBeChecked();
  });

  it('says that new files that are not images are no longer stored when only images are kept', async () => {
    await show(fakeRetention(), { keepOnlyImages: true });
    expect(
      screen.getByText('New files that are not images are no longer stored; this cleans what was stored before.'),
    ).toBeInTheDocument();
  });

  it('disables the non-image choice when no kind of file that is not an image is known', async () => {
    const api = { ...fakeRetention(), getRetentionProductTypes: () => Promise.resolve({ items: [] }) };
    render(
      <TestProviders>
        <SimpleRetentionPanel api={api} pollMs={0} />
      </TestProviders>,
    );
    const toggle = await screen.findByRole('switch', { name: 'Delete files that are not images' });
    await waitFor(() => {
      expect(toggle).toBeDisabled();
    });
    expect(toggle).toHaveAccessibleDescription('No kind of file that is not an image is known yet.');
  });

  it('shows the choices only to a user who can manage the storage', async () => {
    render(
      <TestProviders>
        <PermissionsProvider granted={new Set(['config.view'])}>
          <SimpleRetentionPanel api={fakeRetention()} pollMs={0} />
        </PermissionsProvider>
      </TestProviders>,
    );
    expect(await screen.findByText('Changing what is deleted needs the permission to manage the storage.')).toBeInTheDocument();
    expect(screen.queryByRole('switch')).toBeNull();
  });

  it('has no accessibility violation in either theme, and each choice has its switch role and description', async () => {
    await expectAccessibleInBothThemes(
      <TestProviders>
        <SimpleRetentionPanel api={fakeRetention()} pollMs={0} />
      </TestProviders>,
    );
    await show(fakeRetention());
    const list = screen.getByRole('list');
    expect(within(list).getAllByRole('switch')).toHaveLength(4);
  });
});
