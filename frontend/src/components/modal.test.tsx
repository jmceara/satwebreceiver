// SPDX-License-Identifier: GPL-3.0-or-later

import { render, screen } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { useState } from 'react';
import { describe, expect, it, vi } from 'vitest';

import { expectAccessibleInBothThemes } from '../test/themes';
import { Button } from './Button';
import { ConfirmDialog } from './ConfirmDialog';
import { Input } from './Input';
import { Modal } from './Modal';

function Harness({ onSave }: { readonly onSave?: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        onClick={() => {
          setOpen(true);
        }}
      >
        Open
      </Button>
      <Modal
        open={open}
        title="Edit receiver"
        closeLabel="Close"
        onClose={() => {
          setOpen(false);
        }}
        footer={
          <>
            <Button
              onClick={() => {
                setOpen(false);
              }}
            >
              Cancel
            </Button>
            <Button variant="primary" onClick={onSave}>
              Save
            </Button>
          </>
        }
      >
        <label>
          Name <Input />
        </label>
      </Modal>
    </>
  );
}

describe('Modal', () => {
  it('renders nothing while closed', () => {
    render(<Harness />);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('is a modal dialog named by its title', async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Open' }));
    const dialog = screen.getByRole('dialog', { name: 'Edit receiver' });
    expect(dialog).toHaveAttribute('aria-modal', 'true');
  });

  it('moves focus inside and keeps it there with Tab and Shift+Tab', async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Open' }));
    const dialog = screen.getByRole('dialog');
    expect(dialog).toContainElement(document.activeElement as HTMLElement);
    expect(screen.getByRole('textbox')).toHaveFocus();
    for (let i = 0; i < 8; i += 1) {
      await user.tab();
      expect(dialog).toContainElement(document.activeElement as HTMLElement);
    }
    for (let i = 0; i < 8; i += 1) {
      await user.tab({ shift: true });
      expect(dialog).toContainElement(document.activeElement as HTMLElement);
    }
  });

  it('makes the rest of the page inert while open and restores it on close', async () => {
    const user = userEvent.setup();
    const { container } = render(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Open' }));
    expect(container).toHaveProperty('inert', true);
    await user.click(screen.getByRole('button', { name: 'Cancel' }));
    expect(container).toHaveProperty('inert', false);
  });

  it('does not close with Esc or a click outside', async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Open' }));
    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.click(document.querySelector('.modal-backdrop') as HTMLElement);
    expect(screen.getByRole('dialog')).toBeInTheDocument();
  });

  it('keeps what was typed after Esc and an outside click', async () => {
    const user = userEvent.setup();
    render(<Harness />);
    await user.click(screen.getByRole('button', { name: 'Open' }));
    await user.type(screen.getByRole('textbox'), 'draft');
    await user.keyboard('{Escape}');
    await user.click(document.querySelector('.modal-backdrop') as HTMLElement);
    expect(screen.getByRole('textbox')).toHaveValue('draft');
  });

  it.each(['Close', 'Cancel'])('closes with the explicit %s action and returns focus to the trigger', async (name) => {
    const user = userEvent.setup();
    render(<Harness />);
    const trigger = screen.getByRole('button', { name: 'Open' });
    await user.click(trigger);
    await user.click(screen.getByRole('button', { name }));
    expect(screen.queryByRole('dialog')).toBeNull();
    expect(trigger).toHaveFocus();
  });

  it('runs the primary action from the footer', async () => {
    const onSave = vi.fn();
    const user = userEvent.setup();
    render(<Harness onSave={onSave} />);
    await user.click(screen.getByRole('button', { name: 'Open' }));
    await user.click(screen.getByRole('button', { name: 'Save' }));
    expect(onSave).toHaveBeenCalledTimes(1);
  });

  it('has no accessibility violations in both themes', async () => {
    await expectAccessibleInBothThemes(
      <Modal open title="Edit receiver" closeLabel="Close" onClose={() => undefined} footer={<Button>Cancel</Button>}>
        <label>
          Name <Input />
        </label>
      </Modal>,
    );
  });
});

function ConfirmHarness({ onDelete }: { readonly onDelete: () => void }) {
  const [open, setOpen] = useState(false);
  return (
    <>
      <Button
        variant="danger"
        onClick={() => {
          setOpen(true);
        }}
      >
        Delete
      </Button>
      <ConfirmDialog
        open={open}
        title="Delete profile"
        message="This cannot be undone."
        confirmLabel="Delete it"
        cancelLabel="Keep it"
        closeLabel="Close"
        onCancel={() => {
          setOpen(false);
        }}
        onConfirm={() => {
          onDelete();
          setOpen(false);
        }}
      />
    </>
  );
}

describe('ConfirmDialog', () => {
  it('runs the destructive action only after confirming', async () => {
    const onDelete = vi.fn();
    const user = userEvent.setup();
    render(<ConfirmHarness onDelete={onDelete} />);
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(onDelete).not.toHaveBeenCalled();
    expect(screen.getByRole('dialog', { name: 'Delete profile' })).toHaveTextContent('This cannot be undone.');
    await user.click(screen.getByRole('button', { name: 'Delete it' }));
    expect(onDelete).toHaveBeenCalledTimes(1);
    expect(screen.queryByRole('dialog')).toBeNull();
  });

  it('starts on the safe choice, and cancelling or closing never runs the action', async () => {
    const onDelete = vi.fn();
    const user = userEvent.setup();
    render(<ConfirmHarness onDelete={onDelete} />);
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    expect(screen.getByRole('button', { name: 'Keep it' })).toHaveFocus();
    await user.keyboard('{Escape}');
    expect(screen.getByRole('dialog')).toBeInTheDocument();
    await user.click(screen.getByRole('button', { name: 'Close' }));
    expect(screen.queryByRole('dialog')).toBeNull();
    await user.click(screen.getByRole('button', { name: 'Delete' }));
    await user.click(screen.getByRole('button', { name: 'Keep it' }));
    expect(onDelete).not.toHaveBeenCalled();
  });

  it('uses the solid danger style for a destructive confirmation and primary for a neutral one', () => {
    const noop = () => undefined;
    const { rerender } = render(
      <ConfirmDialog open title="T" message="M" confirmLabel="Yes" cancelLabel="No" closeLabel="X" onConfirm={noop} onCancel={noop} />,
    );
    expect(screen.getByRole('button', { name: 'Yes' })).toHaveClass('button-danger-solid');
    rerender(
      <ConfirmDialog open tone="neutral" title="T" message="M" confirmLabel="Yes" cancelLabel="No" closeLabel="X" onConfirm={noop} onCancel={noop} />,
    );
    expect(screen.getByRole('button', { name: 'Yes' })).toHaveClass('button-primary');
  });

  it('opens above another modal and returns focus to it', async () => {
    const user = userEvent.setup();
    function Nested() {
      const [confirm, setConfirm] = useState(false);
      return (
        <Modal open title="Outer" closeLabel="Close outer" onClose={() => undefined}>
          <Button
            onClick={() => {
              setConfirm(true);
            }}
          >
            Remove
          </Button>
          <ConfirmDialog
            open={confirm}
            title="Inner"
            message="Sure?"
            confirmLabel="Yes"
            cancelLabel="No"
            closeLabel="Close inner"
            onConfirm={() => {
              setConfirm(false);
            }}
            onCancel={() => {
              setConfirm(false);
            }}
          />
        </Modal>
      );
    }
    render(<Nested />);
    await user.click(screen.getByRole('button', { name: 'Remove' }));
    expect(screen.getByRole('button', { name: 'No' })).toHaveFocus();
    await user.click(screen.getByRole('button', { name: 'No' }));
    expect(screen.getByRole('button', { name: 'Remove' })).toHaveFocus();
    expect(screen.getByRole('dialog', { name: 'Outer' })).not.toHaveProperty('inert', true);
  });

  it('has no accessibility violations in both themes', async () => {
    const noop = () => undefined;
    await expectAccessibleInBothThemes(
      <ConfirmDialog open title="Delete profile" message="This cannot be undone." confirmLabel="Delete it" cancelLabel="Keep it" closeLabel="Close" onConfirm={noop} onCancel={noop} />,
    );
  });
});
