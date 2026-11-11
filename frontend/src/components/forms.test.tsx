// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { describe, expect, it, vi } from 'vitest';

import { expectAccessibleInBothThemes } from '../test/themes';
import { Field } from './Field';
import { FormGrid } from './FormGrid';
import { Input } from './Input';
import { Select } from './Select';
import { Switch } from './Switch';
import { Textarea } from './Textarea';

describe('Field', () => {
  it('associates the label with the control', () => {
    render(<Field label="Frequency">{(control) => <Input {...control} />}</Field>);
    expect(screen.getByLabelText('Frequency')).toBeInstanceOf(HTMLInputElement);
  });

  it('links the help and the error to the control and marks it invalid', () => {
    render(
      <Field label="Frequency" help="In megahertz" error="Out of range">
        {(control) => <Input {...control} />}
      </Field>,
    );
    const input = screen.getByLabelText('Frequency');
    expect(input).toHaveAccessibleDescription('In megahertz Out of range');
    expect(input).toBeInvalid();
    expect(screen.getByText('Out of range').closest('.field')).toHaveClass('has-error');
  });

  it('has no description and is valid without help or error', () => {
    render(<Field label="Name">{(control) => <Input {...control} />}</Field>);
    const input = screen.getByLabelText('Name');
    expect(input).not.toHaveAttribute('aria-describedby');
    expect(input).toBeValid();
  });

  it('requires the control and shows a marker that screen readers skip', () => {
    render(
      <Field label="Name" required>
        {(control) => <Input {...control} />}
      </Field>,
    );
    expect(screen.getByLabelText(/Name/)).toBeRequired();
    expect(screen.getByText('*')).toHaveAttribute('aria-hidden', 'true');
  });

  it('flags a field that needs a restart or affects reception, with text and not only color', () => {
    render(
      <>
        <Field label="Port" flag={{ kind: 'restart', text: 'Restart required' }}>
          {(control) => <Input {...control} />}
        </Field>
        <Field label="Gain" flag={{ kind: 'reception', text: 'Affects reception' }}>
          {(control) => <Input {...control} />}
        </Field>
      </>,
    );
    expect(screen.getByText('Restart required').closest('[data-flag]')).toHaveAttribute('data-flag', 'restart');
    expect(screen.getByText('Affects reception').closest('[data-flag]')).toHaveAttribute('data-flag', 'reception');
  });

  it('works with a select and a textarea', () => {
    render(
      <>
        <Field label="Mode">
          {(control) => (
            <Select {...control}>
              <option>A</option>
            </Select>
          )}
        </Field>
        <Field label="Notes">{(control) => <Textarea {...control} />}</Field>
      </>,
    );
    expect(screen.getByLabelText('Mode')).toHaveClass('input');
    expect(screen.getByLabelText('Notes')).toHaveClass('input');
  });

  it('accepts typing and is skipped when disabled', async () => {
    const user = userEvent.setup();
    render(
      <>
        <Field label="Name">{(control) => <Input {...control} />}</Field>
        <Field label="Locked">{(control) => <Input {...control} disabled />}</Field>
      </>,
    );
    await user.type(screen.getByLabelText('Name'), 'abc');
    expect(screen.getByLabelText('Name')).toHaveValue('abc');
    await user.tab();
    expect(screen.getByLabelText('Locked')).not.toHaveFocus();
  });

  it('spans both columns when wide', () => {
    render(
      <FormGrid>
        <Field label="Wide" wide>
          {(control) => <Input {...control} />}
        </Field>
      </FormGrid>,
    );
    expect(screen.getByLabelText('Wide').closest('.field')).toHaveClass('field-full');
    expect(document.querySelector('.form-grid')).not.toBeNull();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <FormGrid>
        <Field label="Frequency" help="In megahertz" required flag={{ kind: 'restart', text: 'Restart required' }}>
          {(control) => <Input {...control} />}
        </Field>
        <Field label="Gain" error="Too high">
          {(control) => <Input {...control} />}
        </Field>
        <Field label="Notes" wide>
          {(control) => <Textarea {...control} />}
        </Field>
      </FormGrid>,
    );
  });
});

describe('Switch', () => {
  it('is a switch named by its label and described by its help', () => {
    render(<Switch label="Bias-T" help="Powers the antenna amplifier" />);
    const control = screen.getByRole('switch', { name: 'Bias-T' });
    expect(control).toHaveAccessibleDescription('Powers the antenna amplifier');
    expect(control).not.toBeChecked();
  });

  it('toggles with the Space key and reports the change', async () => {
    const onChange = vi.fn();
    const user = userEvent.setup();
    render(<Switch label="AGC" onChange={onChange} />);
    await user.tab();
    expect(screen.getByRole('switch')).toHaveFocus();
    await user.keyboard(' ');
    expect(screen.getByRole('switch')).toBeChecked();
    expect(onChange).toHaveBeenCalledTimes(1);
  });

  it('toggles when its label is clicked', async () => {
    const user = userEvent.setup();
    render(<Switch label="AGC" />);
    await user.click(screen.getByText('AGC'));
    expect(screen.getByRole('switch')).toBeChecked();
  });

  it('does not toggle when disabled', async () => {
    const user = userEvent.setup();
    render(<Switch label="AGC" disabled />);
    await user.click(screen.getByText('AGC'));
    expect(screen.getByRole('switch')).not.toBeChecked();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <>
        <Switch label="Off" help="Help" />
        <Switch label="On" defaultChecked />
        <Switch label="Disabled" disabled />
      </>,
    );
  });
});
