// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import { MemoryRouter } from 'react-router';
import { beforeEach, describe, expect, it, vi } from 'vitest';

import { CANCELLED, SAVED, type ItemSaveResult } from '../../modules/configuration/itemSave';
import { DescriptionView, renderDescription } from '../../test/collection';
import { collectionFixture } from '../../test/collectionFixtures';
import { TestProviders } from '../../test/providers';
import { expectAccessibleInBothThemes } from '../../test/themes';
import { STATE_MARKS } from './StateMark';
import { visibleGroups } from './SettingsBody';

beforeEach(() => {
  window.localStorage.clear();
});

const settingsOf = () => screen.getByRole('region', { name: 'Alpha receiver: Settings' });

describe('the detail body', () => {
  it('draws every kind from the fixture with no card inside the body', () => {
    const { container } = renderDescription(collectionFixture(), { mode: 'advanced' });
    // Text and facts, with the flow, the unit, the mono value and the note.
    expect(screen.getByText('Alpha receives the L-band downlink.')).toBeInTheDocument();
    const flow = screen.getByRole('list', { name: 'Flow' });
    expect(within(flow).getAllByRole('listitem').map((step) => step.textContent)).toEqual([
      'Receiver',
      'Demodulation',
      'Decoding',
      'Products',
    ]);
    expect(screen.getByText('1694.1')).toHaveClass('mono');
    expect(screen.getByText('Verified 2026-11-01 (operator guide)')).toBeInTheDocument();
    // Stages: number, name, kind, state or types.
    expect(screen.getByText('Demodulator')).toBeInTheDocument();
    expect(screen.getByText('symbols → frames')).toBeInTheDocument();
    // Chips: an unsupported one is dashed and says so; an empty group says so.
    expect(screen.getByText('LRIT').closest('li')).toHaveClass('unsupported');
    expect(screen.getByText('None declared')).toBeInTheDocument();
    // Events: newest first.
    const events = screen.getByRole('region', { name: 'Alpha receiver: History' });
    const texts = within(events).getAllByRole('listitem').map((row) => row.textContent);
    expect(texts[0]).toContain('The device was unplugged');
    expect(texts[1]).toContain('Stopped by the operator');
    // Alert with its link to another item.
    expect(screen.getByRole('link', { name: 'Open the beta item' })).toHaveAttribute('href', '/fixture-manager/beta');
    expect(container.querySelector('.detail-body .card')).toBeNull();
  });

  it('shows a choice the driver fixes as a fact', () => {
    renderDescription(collectionFixture(), { mode: 'advanced' });
    expect(within(settingsOf()).queryByRole('combobox', { name: 'Sample rate' })).toBeNull();
    expect(within(settingsOf()).getByText('3 MS/s')).toBeInTheDocument();
  });

  it('gives every state its own shape', () => {
    const shapes = new Set(Object.values(STATE_MARKS).map((mark) => mark.shape));
    expect(shapes.size).toBe(Object.keys(STATE_MARKS).length);
  });
});

describe('settings and the interface mode', () => {
  it('hides the advanced fields in the Simple mode, drops an empty group and counts what is hidden', () => {
    renderDescription(collectionFixture(), { mode: 'simple' });
    const settings = settingsOf();
    expect(within(settings).getByRole('textbox', { name: 'Gain' })).toBeInTheDocument();
    expect(within(settings).queryByRole('textbox', { name: 'Frequency correction' })).toBeNull();
    expect(within(settings).queryByRole('button', { name: 'Tuning' })).toBeNull();
    expect(within(settings).getByText('3 more settings are shown in Advanced mode.')).toBeInTheDocument();
    expect(within(settings).queryByText('fixture.gain')).toBeNull();
  });

  it('shows every field and the option keys in the Advanced mode', () => {
    renderDescription(collectionFixture(), { mode: 'advanced' });
    const settings = settingsOf();
    fireEvent.click(within(settings).getByRole('button', { name: 'Tuning' }));
    expect(within(settings).getByRole('textbox', { name: 'Frequency correction' })).toBeInTheDocument();
    expect(within(settings).getByRole('combobox', { name: 'Automatic gain' })).toBeInTheDocument();
    expect(within(settings).getByText('fixture.gain')).toBeInTheDocument();
    expect(within(settings).queryByText(/more settings are shown/)).toBeNull();
  });

  it('opens and closes groups, the first open, with aria-expanded', () => {
    renderDescription(collectionFixture(), { mode: 'advanced' });
    const settings = settingsOf();
    const reception = within(settings).getByRole('button', { name: 'Reception' });
    const tuning = within(settings).getByRole('button', { name: 'Tuning' });
    expect(reception).toHaveAttribute('aria-expanded', 'true');
    expect(tuning).toHaveAttribute('aria-expanded', 'false');
    fireEvent.click(reception);
    expect(reception).toHaveAttribute('aria-expanded', 'false');
    expect(within(settings).queryByRole('textbox', { name: 'Gain' })).toBeNull();
  });

  it('shows a group list beside one group, and one group alone', () => {
    const { unmount } = renderDescription(collectionFixture(), { mode: 'advanced', navigation: { type: 'list' } });
    const groups = within(settingsOf()).getByRole('navigation', { name: 'Groups of settings' });
    expect(within(groups).getByRole('button', { name: /^Reception/ })).toHaveAttribute('aria-current', 'true');
    fireEvent.click(within(groups).getByRole('button', { name: /^Tuning/ }));
    expect(within(settingsOf()).getByRole('textbox', { name: 'Label' })).toBeInTheDocument();
    expect(within(settingsOf()).queryByRole('textbox', { name: 'Gain' })).toBeNull();
    unmount();
    renderDescription(collectionFixture(), { mode: 'advanced', navigation: { type: 'single', group: 'tuning' } });
    expect(within(settingsOf()).getByRole('textbox', { name: 'Label' })).toBeInTheDocument();
    expect(within(settingsOf()).queryByRole('textbox', { name: 'Gain' })).toBeNull();
  });

  it('counts the hidden fields and keeps a field with a problem', () => {
    const block = collectionFixture().items[0]?.sections[1]?.blocks[0];
    if (block?.kind !== 'settings') throw new Error('the fixture has no settings section');
    const { groups } = block;
    const simple = visibleGroups(groups, 'simple');
    expect(simple.hidden).toBe(3);
    expect(simple.groups.map((group) => group.id)).toEqual(['reception']);
    const withProblem = visibleGroups(groups, 'simple', (field) => field.option === 'label');
    expect(withProblem.hidden).toBe(2);
    expect(withProblem.groups.map((group) => group.id)).toEqual(['reception', 'tuning']);
  });
});

describe('saving one item', () => {
  it('sends only the changed options of this item and clears the edits on success', async () => {
    const save = vi.fn((): Promise<ItemSaveResult> => Promise.resolve(SAVED));
    const dirty = vi.fn();
    renderDescription(collectionFixture(save), { mode: 'simple', onDirtyChange: dirty });
    const settings = settingsOf();
    expect(within(settings).getByText('No unsaved changes')).toBeInTheDocument();
    expect(within(settings).getByRole('button', { name: 'Save' })).toBeDisabled();
    fireEvent.change(within(settings).getByRole('textbox', { name: 'Gain' }), { target: { value: '32' } });
    fireEvent.click(within(settings).getByRole('switch', { name: 'Bias tee' }));
    expect(within(settings).getByText('2 unsaved changes')).toBeInTheDocument();
    expect(dirty).toHaveBeenLastCalledWith(true);
    fireEvent.click(within(settings).getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(within(settings).getByText('No unsaved changes')).toBeInTheDocument();
    });
    expect(save).toHaveBeenCalledTimes(1);
    expect(save).toHaveBeenCalledWith({ gain: 32, biasTee: true });
    expect(within(settings).getByRole('textbox', { name: 'Gain' })).toHaveValue('32');
    await waitFor(() => {
      expect(dirty).toHaveBeenLastCalledWith(false);
    });
  });

  it('puts the server problems on the fields and shows a hidden field again', async () => {
    const save = vi.fn(
      (): Promise<ItemSaveResult> =>
        Promise.resolve({ ok: false, cancelled: false, details: { gain: { '': 'Gain above 40 dB' }, ppm: { '': 'Too large' } }, message: 'Check the fields.' }),
    );
    renderDescription(collectionFixture(save), { mode: 'simple' });
    const settings = settingsOf();
    fireEvent.change(within(settings).getByRole('textbox', { name: 'Gain' }), { target: { value: '45' } });
    fireEvent.click(within(settings).getByRole('button', { name: 'Save' }));
    expect(await within(settings).findByText('Gain above 40 dB')).toBeInTheDocument();
    expect(within(settings).getByRole('textbox', { name: 'Gain' })).toHaveAttribute('aria-invalid', 'true');
    expect(within(settings).getByRole('textbox', { name: 'Frequency correction' })).toBeInTheDocument();
    expect(within(settings).getByText('Too large')).toBeInTheDocument();
    expect(within(settings).getByText('2 more settings are shown in Advanced mode.')).toBeInTheDocument();
    expect(within(settings).getByText('Check the fields.')).toBeInTheDocument();
    expect(within(settings).getByText('1 unsaved change')).toBeInTheDocument();
  });

  it('discards the edits and keeps them when the confirmation is declined', async () => {
    const save = vi.fn((): Promise<ItemSaveResult> => Promise.resolve(CANCELLED));
    renderDescription(collectionFixture(save), { mode: 'simple' });
    const settings = settingsOf();
    const gain = within(settings).getByRole('textbox', { name: 'Gain' });
    fireEvent.change(gain, { target: { value: '10' } });
    fireEvent.click(within(settings).getByRole('button', { name: 'Save' }));
    await waitFor(() => {
      expect(save).toHaveBeenCalledTimes(1);
    });
    expect(within(settings).getByText('1 unsaved change')).toBeInTheDocument();
    // The button is off until the answer of the save is in, which takes longer on a busy machine.
    await waitFor(() => {
      expect(within(settings).getByRole('button', { name: 'Discard' })).toBeEnabled();
    });
    fireEvent.click(within(settings).getByRole('button', { name: 'Discard' }));
    expect(gain).toHaveValue('20');
    expect(within(settings).getByText('No unsaved changes')).toBeInTheDocument();
  });

  it('does not send a number it cannot read', () => {
    const save = vi.fn((): Promise<ItemSaveResult> => Promise.resolve(SAVED));
    renderDescription(collectionFixture(save), { mode: 'simple' });
    const settings = settingsOf();
    fireEvent.change(within(settings).getByRole('textbox', { name: 'Gain' }), { target: { value: 'loud' } });
    expect(within(settings).getByText('Enter a number.')).toBeInTheDocument();
    expect(within(settings).getByRole('button', { name: 'Save' })).toBeDisabled();
  });

  it('is written in Brazilian Portuguese too', () => {
    renderDescription(collectionFixture(), { mode: 'simple', language: 'pt-BR' });
    expect(within(settingsOf()).getByText('Nenhuma alteração não salva')).toBeInTheDocument();
    expect(within(settingsOf()).getByText('Mais 3 configurações aparecem no modo avançado.')).toBeInTheDocument();
  });
});

describe('accessibility', () => {
  it('has no violations in both themes, in both modes', async () => {
    for (const mode of ['simple', 'advanced'] as const) {
      await expectAccessibleInBothThemes(
        <MemoryRouter>
          <TestProviders mode={mode}>
            <DescriptionView description={collectionFixture()} />
          </TestProviders>
        </MemoryRouter>,
      );
    }
  });

  it('labels the state marks by the exact state name', () => {
    render(
      <MemoryRouter>
        <TestProviders mode="advanced">
          <DescriptionView description={collectionFixture()} />
        </TestProviders>
      </MemoryRouter>,
    );
    expect(screen.getAllByRole('img', { name: 'Error' }).length).toBeGreaterThan(0);
  });
});
