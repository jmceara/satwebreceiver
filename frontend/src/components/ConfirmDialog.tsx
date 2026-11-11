// SPDX-License-Identifier: GPL-3.0-or-later

import { Info, TriangleAlert } from 'lucide-react';
import type { ReactNode } from 'react';

import { Button } from './Button';
import { Icon } from './Icon';
import { Modal } from './Modal';

interface ConfirmDialogProps {
  readonly open: boolean;
  readonly title: string;
  readonly message: ReactNode;
  readonly confirmLabel: string;
  readonly cancelLabel: string;
  readonly closeLabel: string;
  /** Runs the action. Nothing happens before this call. */
  readonly onConfirm: () => void;
  readonly onCancel: () => void;
  /** `danger` (default) for a destructive action; `neutral` for any other confirmation. */
  readonly tone?: 'danger' | 'neutral' | undefined;
}

/** Confirmation required before a destructive action. Focus starts on the safe choice (cancel). */
export function ConfirmDialog({
  open,
  title,
  message,
  confirmLabel,
  cancelLabel,
  closeLabel,
  onConfirm,
  onCancel,
  tone = 'danger',
}: ConfirmDialogProps) {
  return (
    <Modal
      open={open}
      title={title}
      closeLabel={closeLabel}
      onClose={onCancel}
      size="small"
      confirmLayer
      footer={
        <>
          <Button data-autofocus onClick={onCancel}>
            {cancelLabel}
          </Button>
          <Button variant={tone === 'danger' ? 'danger-solid' : 'primary'} onClick={onConfirm}>
            {confirmLabel}
          </Button>
        </>
      }
    >
      <div className="confirm-message">
        <span className={tone === 'danger' ? 'confirm-icon' : 'confirm-icon neutral'}>
          <Icon icon={tone === 'danger' ? TriangleAlert : Info} />
        </span>
        <div className="confirm-text">{message}</div>
      </div>
    </Modal>
  );
}
