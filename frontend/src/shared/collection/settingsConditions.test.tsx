// SPDX-License-Identifier: GPL-3.0-or-later

import { fireEvent, render, screen } from '@testing-library/react';
import { useState } from 'react';
import { MemoryRouter } from 'react-router';
import { describe, expect, it, vi } from 'vitest';

import { SAVED } from '../../modules/configuration/itemSave';
import { renderDescriptionInStyle } from '../../test/collection';
import { TestProviders } from '../../test/providers';
import { DetailBody } from './DetailBody';
import { sectionSummary } from './LevelsShell';
import type { ItemSection, ScreenDescription, SettingsBlock } from './types';

/** A gain mode and the fields of each mode, a checked number and a frequency typed with a comma. */
function block(save = vi.fn(() => Promise.resolve(SAVED))): SettingsBlock {
  return {
    kind: 'settings',
    save,
    groups: [
      {
        id: 'gain',
        label: 'Gain',
        fields: [
          {
            key: 'x.mode',
            option: 'mode',
            label: 'Gain control',
            mode: 'simple',
            control: { type: 'choice', choices: [{ value: 'overall', label: 'Overall' }, { value: 'stages', label: 'Stages' }] },
            value: 'overall',
          },
          {
            key: 'x.db',
            option: 'db',
            label: 'Overall gain',
            mode: 'simple',
            control: { type: 'number', unit: 'dB' },
            value: 20,
            check: (value) => (typeof value === 'number' && value <= 45 ? undefined : 'At most 45 dB.'),
            shownWhen: { option: 'mode', values: ['overall'] },
          },
          {
            key: 'x.lna',
            option: 'lna',
            label: 'LNA',
            mode: 'advanced',
            control: { type: 'number' },
            value: 3,
            shownWhen: { option: 'mode', values: ['stages'] },
          },
        ],
      },
    ],
  };
}

function Host({ settings, extraNotice }: { readonly settings: SettingsBlock; readonly extraNotice: boolean }) {
  const section: ItemSection = {
    id: 'settings',
    label: 'Settings',
    blocks: [...(extraNotice ? [{ kind: 'text' as const, text: 'Reading…' }] : []), settings],
  };
  return <DetailBody section={section} />;
}

function Switcher({ settings }: { readonly settings: SettingsBlock }) {
  const [notice, setNotice] = useState(true);
  return (
    <>
      <button type="button" onClick={() => { setNotice(false); }}>
        Done reading
      </button>
      <Host settings={settings} extraNotice={notice} />
    </>
  );
}

function renderBody(settings: SettingsBlock) {
  return render(
    <MemoryRouter>
      <TestProviders mode="advanced">
        <Switcher settings={settings} />
      </TestProviders>
    </MemoryRouter>,
  );
}

describe('fields shown on a condition', () => {
  it('draws the fields of the value chosen now, and does not count the others as hidden', () => {
    renderBody(block());
    expect(screen.getByLabelText('Overall gain')).toBeInTheDocument();
    expect(screen.queryByLabelText('LNA')).toBeNull();
    fireEvent.change(screen.getByLabelText('Gain control'), { target: { value: 'stages' } });
    expect(screen.queryByLabelText('Overall gain')).toBeNull();
    expect(screen.getByLabelText('LNA')).toBeInTheDocument();
    expect(screen.queryByText(/more settings are shown/)).toBeNull();
  });

  it('counts the stored values in the summary of levels', () => {
    const summary = sectionSummary({ id: 's', label: 'S', blocks: [block()] }, 'advanced', (key, values) => `${key}:${String(values?.['count'] ?? '')}`);
    expect(summary).toBe('collection.settingsCount:2');
  });
});

describe('the checks of a field', () => {
  it('says what is wrong and holds the save until it is fixed', () => {
    renderBody(block());
    fireEvent.change(screen.getByLabelText('Overall gain'), { target: { value: '60' } });
    expect(screen.getByText('At most 45 dB.')).toBeInTheDocument();
    expect(screen.getByRole('button', { name: 'Save' })).toBeDisabled();
    fireEvent.change(screen.getByLabelText('Overall gain'), { target: { value: '30' } });
    expect(screen.getByRole('button', { name: 'Save' })).toBeEnabled();
  });

  it('reads a decimal comma', () => {
    const save = vi.fn(() => Promise.resolve(SAVED));
    renderBody(block(save));
    fireEvent.change(screen.getByLabelText('Overall gain'), { target: { value: '19,5' } });
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(save).toHaveBeenCalledWith({ db: 19.5 });
  });

  it('keeps the edits when a notice above the settings goes away', () => {
    renderBody(block());
    fireEvent.change(screen.getByLabelText('Overall gain'), { target: { value: '30' } });
    fireEvent.click(screen.getByRole('button', { name: 'Done reading' }));
    expect(screen.getByLabelText('Overall gain')).toHaveValue('30');
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
  });
});

describe('screen-wide controls and live blocks', () => {
  it('draws the toolbar under the title and a live block in its section', () => {
    const description: ScreenDescription = {
      module: 'live-manager',
      title: 'Live',
      purpose: 'Things that act at once.',
      noun: { one: 'thing', many: 'things' },
      items: [
        {
          id: 'one',
          name: 'One',
          description: 'The only one',
          state: { name: 'Available' },
          sections: [{ id: 'overview', label: 'Overview', blocks: [{ kind: 'live', content: <button type="button">Tune now</button> }] }],
        },
      ],
      empty: { title: 'None', text: 'Nothing.' },
      toolbar: <button type="button">Search again</button>,
    };
    renderDescriptionInStyle(description);
    expect(screen.getByRole('button', { name: 'Search again' }).closest('.collection-toolbar')).not.toBeNull();
    expect(screen.getByRole('button', { name: 'Tune now' }).closest('.detail-live')).not.toBeNull();
  });
});

describe('a set chosen with checkboxes and a condition on several fields (task 339)', () => {
  function sets(save = vi.fn(() => Promise.resolve(SAVED))): SettingsBlock {
    return {
      kind: 'settings',
      save,
      groups: [
        {
          id: 'what',
          label: 'What',
          fields: [
            {
              key: 'x.kind',
              option: 'kind',
              label: 'Kind',
              mode: 'simple',
              control: { type: 'choice', choices: [{ value: 'a', label: 'A' }, { value: 'b', label: 'B' }] },
              value: 'a',
            },
            {
              key: 'x.colours',
              option: 'colours',
              label: 'Colours',
              help: 'Nothing chosen is every colour.',
              mode: 'simple',
              control: {
                type: 'choices',
                groups: [{ title: 'Warm', choices: [{ value: 'red', label: 'Red', hint: '3 stored' }, { value: 'amber', label: 'Amber' }] }],
                allLabel: 'Every colour',
              },
              value: ['red'],
            },
            {
              key: 'x.size',
              option: 'size',
              label: 'Size',
              mode: 'simple',
              control: { type: 'number' },
              value: 2,
              // Drawn for kind B with red chosen only.
              shownWhen: (valueOf) => {
                const colours = valueOf('colours');
                return valueOf('kind') === 'b' && Array.isArray(colours) && colours.includes('red');
              },
            },
          ],
        },
      ],
    };
  }

  it('draws the set as checkboxes with All, saves it in order, and an edit back to the stored set is no change', () => {
    const save = vi.fn(() => Promise.resolve(SAVED));
    renderBody(sets(save));
    const group = screen.getByRole('group', { name: 'Colours' });
    const help = screen.getByText('Nothing chosen is every colour.');
    expect(group.getAttribute('aria-describedby')?.split(' ')).toContain(help.id);
    expect(screen.getByRole('checkbox', { name: 'Every colour' })).not.toBeChecked();
    expect(screen.getByRole('checkbox', { name: /Red.*3 stored/ })).toBeChecked();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Amber' }));
    expect(screen.getByText('1 unsaved change')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Amber' }));
    expect(screen.getByText('No unsaved changes')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox', { name: 'Amber' }));
    fireEvent.click(screen.getByRole('button', { name: 'Save' }));
    expect(save).toHaveBeenCalledWith({ colours: ['amber', 'red'] });
  });

  it('draws a field whose condition reads several fields only while it holds', () => {
    renderBody(sets());
    expect(screen.queryByLabelText('Size')).toBeNull();
    fireEvent.change(screen.getByLabelText('Kind'), { target: { value: 'b' } });
    expect(screen.getByLabelText('Size')).toBeInTheDocument();
    fireEvent.click(screen.getByRole('checkbox', { name: /Red/ }));
    expect(screen.queryByLabelText('Size')).toBeNull();
    // Nothing chosen is All again.
    expect(screen.getByRole('checkbox', { name: 'Every colour' })).toBeChecked();
  });
});
