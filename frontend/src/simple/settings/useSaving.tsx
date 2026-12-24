// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import { isApiClientError } from '../../api/errors';
import { useI18n } from '../../i18n/useI18n';
import { SimpleNote } from '../pieces';

export type SaveFailure = 'changed' | 'refused' | 'noAnswer';

/** Runs a save: busy while it lasts, and why it failed in one of three plain sentences. */
export function useSaving(onSaved: () => void) {
  const [busy, setBusy] = useState(false);
  const [failure, setFailure] = useState<SaveFailure | null>(null);
  const run = async (save: () => Promise<unknown>) => {
    setBusy(true);
    setFailure(null);
    try {
      await save();
      onSaved();
    } catch (error) {
      setFailure(!isApiClientError(error) || error.status === null ? 'noAnswer' : error.errorClass === 'conflict' ? 'changed' : 'refused');
    } finally {
      setBusy(false);
    }
  };
  return { busy, failure, run };
}

export function FailureNote({ failure }: { readonly failure: SaveFailure | null }) {
  const { t } = useI18n();
  if (failure === null) return null;
  return (
    <SimpleNote tone="bad" icon="warning" title={t('simpleApp.failure.title')} alert>
      {t(`simpleApp.failure.${failure}`)}
    </SimpleNote>
  );
}
