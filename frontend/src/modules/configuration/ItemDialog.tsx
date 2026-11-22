// SPDX-License-Identifier: GPL-3.0-or-later

import type { ReactNode } from 'react';

import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { Modal } from '../../components/Modal';
import { useI18n } from '../../i18n/useI18n';

interface ItemDialogProps {
  readonly open: boolean;
  readonly title: string;
  /** Discards the edits of the dialog. */
  readonly onCancel: () => void;
  /** Validates and stores the item; the dialog closes when it succeeds. */
  readonly onSave: () => void;
  readonly saving: boolean;
  /** Why the last save did not happen, when it is not on a control. */
  readonly error: string | null;
  readonly children: ReactNode;
}

/**
 * The dialog that adds or edits one item of a list, or the settings of one record (ADR-035): its
 * own Cancel and Save, the problems of the server inside it, nothing changed before Save.
 */
export function ItemDialog({ open, title, onCancel, onSave, saving, error, children }: ItemDialogProps) {
  const { t } = useI18n();
  return (
    <Modal
      open={open}
      title={title}
      closeLabel={t('common.close')}
      onClose={onCancel}
      size="large"
      footer={
        <>
          <Button onClick={onCancel} disabled={saving}>
            {t('common.cancel')}
          </Button>
          <Button variant="primary" onClick={onSave} disabled={saving} aria-busy={saving}>
            {saving ? t('configuration.itemSaving') : t('configuration.save')}
          </Button>
        </>
      }
    >
      {error !== null && (
        <Alert tone="error" title={t('configuration.notSaved')}>
          {error}
        </Alert>
      )}
      {children}
    </Modal>
  );
}
