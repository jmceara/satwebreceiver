// SPDX-License-Identifier: GPL-3.0-or-later

import { Trash2 } from 'lucide-react';
import { useState } from 'react';

import { isApiClientError } from '../../api/errors';
import { useCan } from '../../app/permissions';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Icon } from '../../components/Icon';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';

/** What the button needs: the deletion of one stored image. */
export type DeleteProductApi = (id: string) => Promise<null>;

/**
 * Deletes the image the viewer shows, after the operator confirms (task 294). Offered only to who
 * may manage the storage; nothing is deleted before the confirmation, and the server's refusal
 * (an image still being received) is shown as it is.
 */
export function DeleteImageButton({
  id,
  remove,
  onDeleted,
}: {
  readonly id: string;
  readonly remove: DeleteProductApi;
  /** The image is gone: the viewer leaves it. */
  readonly onDeleted: () => void;
}) {
  const { t } = useI18n();
  const toasts = useToast();
  const allowed = useCan('storage.manage');
  const [asking, setAsking] = useState(false);
  const [busy, setBusy] = useState(false);
  if (!allowed) return null;

  const confirm = () => {
    setBusy(true);
    remove(id).then(
      () => {
        setBusy(false);
        setAsking(false);
        toasts.notify({ role: 'success', message: t('viewer.delete.done') });
        onDeleted();
      },
      (error: unknown) => {
        setBusy(false);
        setAsking(false);
        toasts.notify({ role: 'error', message: isApiClientError(error) ? error.message : t('viewer.delete.failed') });
      },
    );
  };

  return (
    <>
      <Button
        variant="danger"
        size="small"
        onClick={() => {
          setAsking(true);
        }}
      >
        <Icon icon={Trash2} />
        {t('viewer.delete.button')}
      </Button>
      <ConfirmDialog
        open={asking}
        title={t('viewer.delete.title')}
        message={t('viewer.delete.message')}
        confirmLabel={busy ? '…' : t('viewer.delete.confirm')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onConfirm={confirm}
        onCancel={() => {
          if (!busy) setAsking(false);
        }}
      />
    </>
  );
}
