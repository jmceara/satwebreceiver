// SPDX-License-Identifier: GPL-3.0-or-later

import { act, render, screen, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import type { EnhancementVersion, SavedEnhancement } from '../../api/enhancement';
import { ApiClientError } from '../../api/errors';
import type { ProcessingEntry } from '../../api/processing';
import type { ProductItem, ProductList } from '../../api/types';
import { accessibilityViolations } from '../../test/axe';
import { installMatchMedia } from '../../test/matchMedia';
import { PermissionsProvider } from '../../app/permissions';
import { TestProviders } from '../../test/providers';
import { ProcessingHistory, type ProcessingHistoryApi } from './ProcessingHistory';

const ORIGINAL = 'ab'.repeat(16);
const OTHER = 'cd'.repeat(16);
const FIRST = 'e1'.repeat(16);
const COMPOSED = 'e2'.repeat(16);

const settle = () =>
  act(async () => {
    for (let n = 0; n < 12; n += 1) await Promise.resolve();
    await new Promise((resolve) => setTimeout(resolve, 0));
  });

beforeEach(() => {
  installMatchMedia(false);
});

const chainEntry = (changes: Partial<ProcessingEntry> = {}): ProcessingEntry => ({
  id: FIRST,
  kind: 'chain',
  chain: [
    { id: 'levels', version: 1, parameters: { blackPoint: 1000, whitePoint: 9000 } },
    { id: 'flip', version: 1, parameters: { axis: 'horizontal' } },
  ],
  createdAt: '2026-11-19T10:00:00Z',
  softwareVersion: '0.1.0',
  parents: [{ id: ORIGINAL, available: true }],
  reapplicable: true,
  ...changes,
});

const composition: ProcessingEntry = {
  id: COMPOSED,
  kind: 'composition',
  chain: [],
  recipe: { name: 'Natural colour' },
  createdAt: '2026-11-19T11:00:00Z',
  softwareVersion: '0.1.0',
  parents: [
    { role: 'red', id: ORIGINAL, available: true },
    { role: 'green', id: OTHER, available: false },
    { role: 'blue', id: OTHER, available: false },
  ],
  reapplicable: false,
};

function product(id: string): ProductItem {
  return {
    id,
    satellite: 'goes-19',
    channel: 'C13',
    region: 'Full Disk',
    productType: 'image-abi',
    format: 'png',
    status: 'complete',
    media: 'image',
    time: '2026-11-14T12:05:00.000Z',
    timeFromReception: false,
    widthPx: 120,
    heightPx: 80,
    bitDepth: 8,
    reception: 'goes19',
    sizeBytes: 1_000,
    indexedAt: '2026-11-14T12:30:00.000Z',
  };
}

function harness(entries: readonly ProcessingEntry[]) {
  const getProcessingHistory = vi.fn<ProcessingHistoryApi['getProcessingHistory']>(() => Promise.resolve({ items: entries }));
  const reapplyProcessing = vi.fn<ProcessingHistoryApi['reapplyProcessing']>(() =>
    Promise.resolve<SavedEnhancement>({ created: true, version: { id: 'f3'.repeat(16) } as EnhancementVersion }),
  );
  const deleteDerivedVersion = vi.fn<ProcessingHistoryApi['deleteDerivedVersion']>(() => Promise.resolve(null));
  const getProducts = vi.fn(() => {
    const list: ProductList = { items: [product(OTHER)], total: 1, offset: 0, limit: 8, nextCursor: null };
    return Promise.resolve(list);
  });
  const onChanged = vi.fn();
  const onDeleted = vi.fn();
  const ui = (language?: 'pt-BR') => (
    <MemoryRouter>
      <TestProviders language={language}>
        <ProcessingHistory
          productId={ORIGINAL}
          api={{ getProcessingHistory, reapplyProcessing, deleteDerivedVersion }}
          pickerApi={{ getProducts }}
          base={{ id: ORIGINAL, satellite: 'goes-19', channel: 'C13', region: 'Full Disk' }}
          viewerTo={(id) => `/image-viewer?product=${id}`}
          onChanged={onChanged}
          onDeleted={onDeleted}
        />
      </TestProviders>
    </MemoryRouter>
  );
  return { ui, getProcessingHistory, reapplyProcessing, deleteDerivedVersion, onChanged, onDeleted };
}

const rowsOf = () =>
  within(screen.getByTestId('processing-history'))
    .getAllByRole('listitem')
    .filter((row) => row.hasAttribute('data-version'));

describe('ProcessingHistory', () => {
  it('lists every version with its operations, versions, date, software and parents', async () => {
    const h = harness([chainEntry(), composition]);
    render(h.ui());
    await settle();
    const [chain, composed, ...rest] = rowsOf();
    if (chain === undefined || composed === undefined) throw new Error('two versions are listed');
    expect(rest).toHaveLength(0);
    expect(within(chain).getByText('Chain')).toBeTruthy();
    expect(within(chain).getAllByText(/operation version 1/)).toHaveLength(2);
    expect(within(chain).getByText('Software 0.1.0')).toBeTruthy();
    expect(within(composed).getByText('RGB composition')).toBeTruthy();
    expect(within(composed).getByText(/Natural colour/)).toBeTruthy();
    // The parents of the composition: an original that is gone is said so.
    expect(within(composed).getAllByText('Original removed')).toHaveLength(2);
    // A composition cannot be applied again as a chain.
    expect(within(composed).queryByRole('button', { name: /Apply to another image/ })).toBeNull();
  });

  it('says so when nothing was recorded', async () => {
    const h = harness([]);
    render(h.ui());
    await settle();
    expect(screen.getByText('No processing recorded')).toBeTruthy();
  });

  it('applies a chain to the image that is chosen and tells where the new version is', async () => {
    const h = harness([chainEntry()]);
    const user = userEvent.setup();
    render(h.ui());
    await settle();
    await user.click(screen.getByRole('button', { name: /Apply to another image/ }));
    await settle();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText('Apply to…')).toBeTruthy();
    const choice = within(dialog)
      .getAllByRole('button')
      .find((button) => /C13/.test(button.textContent));
    if (choice === undefined) throw new Error('the picker lists the other image');
    await user.click(choice);
    await settle();
    expect(h.reapplyProcessing).toHaveBeenCalledTimes(1);
    expect(h.reapplyProcessing).toHaveBeenCalledWith(OTHER, FIRST);
    expect(screen.getByText(/new version was stored/)).toBeTruthy();
    expect(h.onChanged).toHaveBeenCalled();
  });

  it('refuses to apply a chain this server can no longer run', async () => {
    const h = harness([chainEntry({ reapplicable: false })]);
    render(h.ui());
    await settle();
    expect(screen.getByText(/no longer has/)).toBeTruthy();
    expect(screen.getByRole<HTMLButtonElement>('button', { name: /Apply to another image/ }).disabled).toBe(true);
  });

  it('deletes a derived version only after a confirmation', async () => {
    const h = harness([chainEntry()]);
    const user = userEvent.setup();
    render(h.ui());
    await settle();
    await user.click(screen.getByRole('button', { name: 'Delete version' }));
    await settle();
    expect(h.deleteDerivedVersion).not.toHaveBeenCalled();
    const dialog = screen.getByRole('dialog');
    expect(within(dialog).getByText(/The original images stay as they are/)).toBeTruthy();
    await user.click(within(dialog).getByRole('button', { name: 'Delete' }));
    await settle();
    expect(h.deleteDerivedVersion).toHaveBeenCalledWith(ORIGINAL, FIRST);
    expect(h.onDeleted).toHaveBeenCalledWith(FIRST);
    expect(screen.getByText(/originals were not touched/)).toBeTruthy();
  });

  it('shows the refusal of the server', async () => {
    const h = harness([chainEntry()]);
    h.deleteDerivedVersion.mockRejectedValueOnce(
      new ApiClientError({ kind: 'api', code: 'image.not_a_derived_version', message: 'm', status: 409 }),
    );
    const user = userEvent.setup();
    render(h.ui());
    await settle();
    await user.click(screen.getByRole('button', { name: 'Delete version' }));
    await settle();
    await user.click(within(screen.getByRole('dialog')).getByRole('button', { name: 'Delete' }));
    await settle();
    expect(screen.getByText(/never deleted here/)).toBeTruthy();
    expect(h.onDeleted).not.toHaveBeenCalled();
  });

  it('is accessible and translated', async () => {
    const h = harness([chainEntry(), composition]);
    const { container } = render(h.ui('pt-BR'));
    await settle();
    expect(screen.getByText('Histórico de processamento')).toBeTruthy();
    expect(screen.getAllByRole('button', { name: 'Excluir versão' })).toHaveLength(2);
    expect(await accessibilityViolations(container)).toEqual([]);
  });
});

describe('ProcessingHistory permissions', () => {
  it('lists the versions without the reapply and delete buttons to a user without images.process', async () => {
    const h = harness([chainEntry(), composition]);
    render(<PermissionsProvider granted={new Set(['images.view'])}>{h.ui()}</PermissionsProvider>);
    await settle();
    expect(rowsOf()).toHaveLength(2);
    expect(screen.queryByRole('button', { name: /Delete/ })).toBeNull();
    expect(screen.queryByRole('button', { name: /Reapply/ })).toBeNull();
  });
});
