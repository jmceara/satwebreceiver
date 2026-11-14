// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';

import { expectAccessibleInBothThemes } from '../test/themes';
import { Field } from './Field';
import { FrequencyInput, formatFrequency, parseFrequency, preferredUnit } from './FrequencyInput';
import { KeyValueTable, duplicateRows, type KeyValueRow, type KeyValueTableProps } from './KeyValueTable';
import { ListEditor, type ListEditorProps } from './ListEditor';

/** A list editor that keeps its rows, as a form does. */
function Networks(props: Partial<ListEditorProps> & { readonly initial?: readonly string[]; readonly onRows?: (rows: string[]) => void }) {
  const { initial = [], onRows, ...rest } = props;
  const [items, setItems] = useState<readonly string[]>(initial);
  return (
    <Field label="Allowed networks" help="One network per entry" group>
      {(control) => (
        <ListEditor
          {...control}
          items={items}
          onChange={(next) => {
            setItems(next);
            onRows?.(next);
          }}
          itemLabel={(index) => `Network ${String(index + 1)}`}
          removeLabel={(index) => `Remove entry ${String(index + 1)}`}
          addLabel="Add an entry"
          emptyText="No entry."
          {...rest}
        />
      )}
    </Field>
  );
}

describe('ListEditor', () => {
  it('shows one named input per item and the empty state', () => {
    const { unmount } = render(<Networks initial={['10.0.0.0/8', '::1/128']} />);
    expect(screen.getByRole('group', { name: 'Allowed networks' })).toHaveAccessibleDescription('One network per entry');
    expect(screen.getByRole('textbox', { name: 'Network 1' })).toHaveValue('10.0.0.0/8');
    expect(screen.getByRole('textbox', { name: 'Network 2' })).toHaveValue('::1/128');
    unmount();
    render(<Networks />);
    expect(screen.getByText('No entry.')).toBeInTheDocument();
  });

  it('adds a row that takes the focus, edits it and removes rows', async () => {
    const user = userEvent.setup();
    const onRows = vi.fn<(rows: string[]) => void>();
    render(<Networks initial={['10.0.0.0/8']} onRows={onRows} />);
    await user.click(screen.getByRole('button', { name: 'Add an entry' }));
    const added = screen.getByRole('textbox', { name: 'Network 2' });
    expect(added).toHaveFocus();
    await user.keyboard('192.168.0.0/16');
    expect(onRows).toHaveBeenLastCalledWith(['10.0.0.0/8', '192.168.0.0/16']);
    await user.click(screen.getByRole('button', { name: 'Remove entry 1' }));
    expect(onRows).toHaveBeenLastCalledWith(['192.168.0.0/16']);
    // The focus goes to the row that took the place of the removed one.
    expect(screen.getByRole('textbox', { name: 'Network 1' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: 'Remove entry 1' }));
    expect(onRows).toHaveBeenLastCalledWith([]);
    expect(screen.getByRole('button', { name: 'Add an entry' })).toHaveFocus();
  });

  it('is used with the keyboard alone', async () => {
    const user = userEvent.setup();
    const onRows = vi.fn<(rows: string[]) => void>();
    render(<Networks onRows={onRows} />);
    await user.tab();
    expect(screen.getByRole('button', { name: 'Add an entry' })).toHaveFocus();
    await user.keyboard('{Enter}');
    await user.keyboard('fd00::/8');
    await user.tab();
    expect(screen.getByRole('button', { name: 'Remove entry 1' })).toHaveFocus();
    expect(onRows).toHaveBeenLastCalledWith(['fd00::/8']);
  });

  it('shows the problem of a row on that row and stops adding at the limit', () => {
    render(<Networks initial={['a', 'b']} errors={{ 1: 'The value does not have the required format.' }} maxItems={2} />);
    const second = screen.getByRole('textbox', { name: 'Network 2' });
    expect(second).toBeInvalid();
    expect(second).toHaveAccessibleDescription('The value does not have the required format.');
    expect(screen.getByRole('textbox', { name: 'Network 1' })).toBeValid();
    expect(screen.getByRole('button', { name: 'Add an entry' })).toBeDisabled();
  });

  it('has no accessibility violation in both themes', async () => {
    await expectAccessibleInBothThemes(<Networks initial={['a', 'b']} errors={{ 0: 'Problem' }} />);
  });
});

type TableProps = Partial<KeyValueTableProps<string>> & {
  readonly initial?: readonly KeyValueRow<string>[];
  readonly onRows?: (rows: KeyValueRow<string>[]) => void;
};

/** A table of parameters and whole numbers that keeps its rows. */
function Overrides({ initial = [], onRows, ...rest }: TableProps) {
  const [rows, setRows] = useState<readonly KeyValueRow<string>[]>(initial);
  return (
    <Field label="Overrides" group>
      {(control) => (
        <KeyValueTable<string>
          {...control}
          rows={rows}
          onChange={(next) => {
            setRows(next);
            onRows?.(next);
          }}
          keyControl={{
            kind: 'select',
            placeholder: 'Choose…',
            choices: [
              { value: 'fftMaxSize', label: 'fftMaxSize' },
              { value: 'poolBlockCount', label: 'poolBlockCount' },
            ],
          }}
          keyHeader="Parameter"
          valueHeader="Value"
          keyLabel={(index) => `Parameter of entry ${String(index + 1)}`}
          valueLabel={(index) => `Value of entry ${String(index + 1)}`}
          removeLabel={(index) => `Remove entry ${String(index + 1)}`}
          renderValue={(row, _index, { onChange, ...control }) => (
            <input
              {...control}
              className="input"
              value={row.value}
              onChange={(event) => {
                onChange(event.target.value);
              }}
            />
          )}
          newValue={() => ''}
          detail={(row) => (row.key === 'fftMaxSize' ? <span>Unit: samples.</span> : null)}
          duplicateText="This key is already used by another entry."
          addLabel="Add an entry"
          emptyText="No entry."
          {...rest}
        />
      )}
    </Field>
  );
}

describe('KeyValueTable', () => {
  it('shows a key select and a value control per row, with the detail of the row', () => {
    render(<Overrides initial={[{ key: 'fftMaxSize', value: '4096' }]} />);
    expect(screen.getByRole('combobox', { name: 'Parameter of entry 1' })).toHaveValue('fftMaxSize');
    expect(screen.getByRole('textbox', { name: 'Value of entry 1' })).toHaveValue('4096');
    expect(screen.getByText('Unit: samples.')).toBeInTheDocument();
  });

  it('adds a row whose key is chosen, edits its value and removes it', async () => {
    const user = userEvent.setup();
    const onRows = vi.fn<(rows: KeyValueRow<string>[]) => void>();
    render(<Overrides initial={[{ key: 'fftMaxSize', value: '4096' }]} onRows={onRows} />);
    await user.click(screen.getByRole('button', { name: 'Add an entry' }));
    const key = screen.getByRole('combobox', { name: 'Parameter of entry 2' });
    expect(key).toHaveFocus();
    expect(key).toHaveValue('');
    // A key used by another row cannot be chosen again.
    expect(screen.getByRole('option', { name: 'fftMaxSize', selected: false })).toBeDisabled();
    await user.selectOptions(key, 'poolBlockCount');
    await user.type(screen.getByRole('textbox', { name: 'Value of entry 2' }), '128');
    expect(onRows).toHaveBeenLastCalledWith([
      { key: 'fftMaxSize', value: '4096' },
      { key: 'poolBlockCount', value: '128' },
    ]);
    // Every key is used: nothing more can be added.
    expect(screen.getByRole('button', { name: 'Add an entry' })).toBeDisabled();
    await user.click(screen.getByRole('button', { name: 'Remove entry 1' }));
    expect(onRows).toHaveBeenLastCalledWith([{ key: 'poolBlockCount', value: '128' }]);
    expect(screen.getByRole('combobox', { name: 'Parameter of entry 1' })).toHaveFocus();
  });

  it('reports a repeated key on the row that repeats it', () => {
    expect([...duplicateRows([{ key: 'a' }, { key: '' }, { key: 'a' }, { key: '' }])]).toEqual([2]);
    render(
      <Overrides
        keyControl={{ kind: 'text' }}
        initial={[
          { key: 'fftMaxSize', value: '1' },
          { key: 'fftMaxSize', value: '2' },
        ]}
      />,
    );
    expect(screen.getAllByRole('textbox', { name: /Parameter of entry/ })[1]).toHaveAccessibleDescription(
      'This key is already used by another entry.',
    );
    expect(screen.getByRole('textbox', { name: 'Parameter of entry 1' })).toBeValid();
  });

  it('shows a problem of the server on its row', () => {
    render(<Overrides initial={[{ key: 'fftMaxSize', value: '3000' }]} errors={{ 0: 'The number must be a power of two.' }} />);
    const value = screen.getByRole('textbox', { name: 'Value of entry 1' });
    expect(value).toBeInvalid();
    expect(value).toHaveAccessibleDescription('The number must be a power of two.');
  });

  it('stops adding at the most rows accepted', () => {
    render(<Overrides keyControl={{ kind: 'text' }} initial={[{ key: 'a', value: '1' }]} maxItems={1} />);
    expect(screen.getByRole('button', { name: 'Add an entry' })).toBeDisabled();
  });

  it('has no accessibility violation in both themes', async () => {
    await expectAccessibleInBothThemes(
      <Overrides initial={[{ key: 'fftMaxSize', value: '4096' }]} errors={{ 0: 'Problem' }} />,
    );
  });
});

describe('the frequency helpers', () => {
  it('read megahertz and kilohertz exactly as whole hertz', () => {
    expect(parseFrequency('1694.1', 'MHz')).toBe(1_694_100_000);
    expect(parseFrequency('1694,1', 'MHz')).toBe(1_694_100_000);
    expect(parseFrequency(' 1700 ', 'MHz')).toBe(1_700_000_000);
    expect(parseFrequency('137.100001', 'MHz')).toBe(137_100_001);
    expect(parseFrequency('1694100.5', 'kHz')).toBe(1_694_100_500);
    expect(parseFrequency('0.1', 'kHz')).toBe(100);
  });

  it('refuse what is not a positive decimal with the decimals of the unit', () => {
    for (const text of ['', 'abc', '-1', '1.2.3', '1e9', '1 694', '137.1000001']) {
      expect(parseFrequency(text, 'MHz'), text).toBeNull();
    }
    expect(parseFrequency('1.0001', 'kHz')).toBeNull();
  });

  it('write hertz in a unit without trailing zeros', () => {
    expect(formatFrequency(1_694_100_000, 'MHz')).toBe('1694.1');
    expect(formatFrequency(1_700_000_000, 'MHz')).toBe('1700');
    expect(formatFrequency(1_694_100_000, 'kHz')).toBe('1694100');
    expect(formatFrequency(137_100_001, 'MHz', ',')).toBe('137,100001');
    expect(preferredUnit(1_694_100_000)).toBe('MHz');
    expect(preferredUnit(500_000)).toBe('kHz');
    expect(preferredUnit(null)).toBe('MHz');
  });
});

function Frequency({ initial, onHertz }: { readonly initial: number | null; readonly onHertz?: (hertz: number | null) => void }) {
  const [value, setValue] = useState(initial);
  return (
    <>
      <FrequencyInput
        aria-label="Frequency of entry 1"
        unitLabel="Unit of entry 1"
        value={value}
        onChange={(hertz) => {
          setValue(hertz);
          onHertz?.(hertz);
        }}
      />
      <button
        type="button"
        onClick={() => {
          setValue(1_694_100_000);
        }}
      >
        Reset
      </button>
    </>
  );
}

describe('FrequencyInput', () => {
  it('shows hertz in megahertz and gives back whole hertz as the operator types', async () => {
    const user = userEvent.setup();
    const onHertz = vi.fn<(hertz: number | null) => void>();
    render(<Frequency initial={1_694_100_000} onHertz={onHertz} />);
    const input = screen.getByRole('textbox', { name: 'Frequency of entry 1' });
    expect(input).toHaveValue('1694.1');
    expect(screen.getByRole('combobox', { name: 'Unit of entry 1' })).toHaveValue('MHz');
    await user.clear(input);
    await user.type(input, '1694.15');
    expect(onHertz).toHaveBeenLastCalledWith(1_694_150_000);
    await user.type(input, 'x');
    expect(onHertz).toHaveBeenLastCalledWith(null);
  });

  it('converts the text when the unit changes and keeps the frequency', async () => {
    const user = userEvent.setup();
    const onHertz = vi.fn<(hertz: number | null) => void>();
    render(<Frequency initial={1_694_100_000} onHertz={onHertz} />);
    await user.selectOptions(screen.getByRole('combobox', { name: 'Unit of entry 1' }), 'kHz');
    expect(screen.getByRole('textbox', { name: 'Frequency of entry 1' })).toHaveValue('1694100');
    expect(onHertz).not.toHaveBeenCalled();
  });

  it('reads a text that was not a frequency again in the new unit', async () => {
    const user = userEvent.setup();
    const onHertz = vi.fn<(hertz: number | null) => void>();
    // Below 1 MHz the value is shown in kilohertz, which accept three decimals.
    render(<Frequency initial={500_000} onHertz={onHertz} />);
    const input = screen.getByRole('textbox', { name: 'Frequency of entry 1' });
    expect(input).toHaveValue('500');
    await user.clear(input);
    await user.type(input, '0.0015');
    expect(onHertz).toHaveBeenLastCalledWith(null);
    await user.selectOptions(screen.getByRole('combobox', { name: 'Unit of entry 1' }), 'MHz');
    expect(onHertz).toHaveBeenLastCalledWith(1_500);
  });

  it('shows a value set by the caller', async () => {
    const user = userEvent.setup();
    render(<Frequency initial={1_700_000_000} />);
    await user.click(screen.getByRole('button', { name: 'Reset' }));
    expect(screen.getByRole('textbox', { name: 'Frequency of entry 1' })).toHaveValue('1694.1');
  });

  it('has no accessibility violation in both themes', async () => {
    await expectAccessibleInBothThemes(<Frequency initial={1_694_100_000} />);
  });
});
