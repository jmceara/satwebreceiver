// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { Pencil } from 'lucide-react';
import { describe, expect, it, vi } from 'vitest';

import { expectAccessibleInBothThemes } from '../test/themes';
import { Button, type ButtonVariant } from './Button';
import { Icon } from './Icon';
import { IconButton } from './IconButton';

const VARIANTS: ButtonVariant[] = ['primary', 'secondary', 'ghost', 'success', 'danger', 'danger-solid', 'outline'];

describe('Button', () => {
  it.each(VARIANTS)('renders the %s variant with its class', (variant) => {
    render(<Button variant={variant}>Label</Button>);
    expect(screen.getByRole('button', { name: 'Label' })).toHaveClass('button', `button-${variant}`);
  });

  it('is secondary and of type button by default, so it never submits a form by accident', () => {
    render(<Button>Label</Button>);
    const button = screen.getByRole('button');
    expect(button).toHaveClass('button-secondary');
    expect(button).toHaveAttribute('type', 'button');
  });

  it('applies the size and block modifiers', () => {
    render(
      <Button size="small" block>
        Label
      </Button>,
    );
    expect(screen.getByRole('button')).toHaveClass('button-small', 'button-block');
  });

  it('is operated with the keyboard', async () => {
    const onClick = vi.fn();
    const user = userEvent.setup();
    render(<Button onClick={onClick}>Label</Button>);
    await user.tab();
    expect(screen.getByRole('button')).toHaveFocus();
    await user.keyboard('{Enter}');
    await user.keyboard(' ');
    expect(onClick).toHaveBeenCalledTimes(2);
  });

  it('does not act when disabled and is skipped by the Tab key', async () => {
    const onClick = vi.fn();
    const user = userEvent.setup();
    render(
      <Button disabled onClick={onClick}>
        Label
      </Button>,
    );
    await user.tab();
    expect(screen.getByRole('button')).not.toHaveFocus();
    await user.click(screen.getByRole('button'));
    expect(onClick).not.toHaveBeenCalled();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <>
        {VARIANTS.map((variant) => (
          <Button key={variant} variant={variant}>
            {variant}
          </Button>
        ))}
        <Button disabled>Disabled</Button>
      </>,
    );
  });
});

describe('IconButton', () => {
  it('takes its accessible name and tooltip from the label', () => {
    render(
      <IconButton label="Edit item" tone="edit">
        <Icon icon={Pencil} />
      </IconButton>,
    );
    const button = screen.getByRole('button', { name: 'Edit item' });
    expect(button).toHaveAttribute('title', 'Edit item');
    expect(button).toHaveClass('icon-button', 'edit');
  });

  it('is operated with the keyboard and can be disabled', async () => {
    const onClick = vi.fn();
    const user = userEvent.setup();
    const { rerender } = render(
      <IconButton label="Edit item" onClick={onClick}>
        <Icon icon={Pencil} />
      </IconButton>,
    );
    await user.tab();
    await user.keyboard('{Enter}');
    expect(onClick).toHaveBeenCalledTimes(1);
    rerender(
      <IconButton label="Edit item" onClick={onClick} disabled>
        <Icon icon={Pencil} />
      </IconButton>,
    );
    expect(screen.getByRole('button')).toBeDisabled();
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <IconButton label="Delete item" tone="danger">
        <Icon icon={Pencil} />
      </IconButton>,
    );
  });
});

describe('Icon', () => {
  it('is hidden from assistive technology when decorative', () => {
    const { container } = render(<Icon icon={Pencil} />);
    expect(container.querySelector('svg')).toHaveAttribute('aria-hidden', 'true');
  });

  it('exposes an image role with a name when a label is given', () => {
    render(<Icon icon={Pencil} label="Edited" />);
    expect(screen.getByRole('img', { name: 'Edited' })).toBeInTheDocument();
  });
});
