// SPDX-License-Identifier: GPL-3.0-or-later

import { useRef, useState, type ReactNode } from 'react';

import type { ApiClient } from '../../api/client';
import { isApiClientError } from '../../api/errors';
import type { ConfigField, ConfigSaved } from '../../api/types';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { locateDetail, optionOf, sameValue, valueAt } from './fieldModel';
import { issueMessage } from './issueMessage';
import { CANCELLED, SAVED, refused, type ItemSaveResult, type SaveItem } from './itemSave';

export type ItemSaveApi = Pick<ApiClient, 'validateConfigSection' | 'saveConfigSection'>;

interface ItemSaveInput {
  readonly api: ItemSaveApi;
  readonly section: string;
  /** The fields of the section, from the schema. */
  readonly fields: readonly ConfigField[];
  /** The document the server sent. */
  readonly settings: Record<string, unknown>;
  /** Revision of that document: the save is refused when someone else saved since. */
  readonly revision: string;
  readonly onSaved: (saved: ConfigSaved, values: Record<string, unknown>) => void;
  /** The server refused the save because the document changed meanwhile. */
  readonly onConflict: () => void;
}

/**
 * The per-item save of a Configuration section (ADR-035 decision 3), for the dialogs of the section
 * and for the Settings section of a collection screen (ADR-038 decision 5): the section as stored
 * with `changes` replacing some options, validated first, a change that affects the reception
 * confirmed, and the server's problems returned by option. The confirmation dialog is `dialog`,
 * to be drawn by the caller.
 */
export function useItemSave({ api, section, fields, settings, revision, onSaved, onConflict }: ItemSaveInput): {
  readonly saveItem: SaveItem;
  readonly dialog: ReactNode;
} {
  const { t } = useI18n();
  const toasts = useToast();

  /** The problems of the server as the details of the options a dialog edits, and the rest as one message. */
  const itemProblems = (list: readonly { path: string; message: string }[]): ItemSaveResult => {
    const details: Record<string, Record<string, string>> = {};
    const other: string[] = [];
    for (const problem of list) {
      const detail = locateDetail(problem.path, fields);
      if (detail === null) {
        other.push(problem.message);
        continue;
      }
      const option = (details[detail.field] ??= {});
      option[detail.sub] ??= problem.message;
    }
    return { ok: false, cancelled: false, details, message: other.length > 0 ? other.join(' ') : null };
  };

  // The confirmation of an item save that affects the reception: the promise the dialog waits on.
  const itemConfirm = useRef<((go: boolean) => void) | null>(null);
  const [confirmingItem, setConfirmingItem] = useState(false);
  const answerItem = (go: boolean) => {
    setConfirmingItem(false);
    const resolve = itemConfirm.current;
    itemConfirm.current = null;
    resolve?.(go);
  };

  const saveItem: SaveItem = async (changes) => {
    const values: Record<string, unknown> = Object.fromEntries(fields.map((field) => [optionOf(field), valueAt(settings, field)]));
    Object.assign(values, changes);
    try {
      const report = await api.validateConfigSection(section, values);
      const blocking = report.issues.filter((issue) => issue.severity === 'error');
      if (blocking.length > 0) {
        return itemProblems(blocking.map((issue) => ({ path: issue.path, message: issueMessage(issue, t) })));
      }
    } catch (error) {
      return refused(isApiClientError(error) ? error.message : t('configuration.saveFailed'));
    }
    const affects = fields.some(
      (field) =>
        field.affectsReception &&
        Object.hasOwn(changes, optionOf(field)) &&
        !sameValue(changes[optionOf(field)], valueAt(settings, field)),
    );
    if (affects) {
      const go = await new Promise<boolean>((resolve) => {
        itemConfirm.current = resolve;
        setConfirmingItem(true);
      });
      if (!go) return CANCELLED;
    }
    try {
      const saved = await api.saveConfigSection(section, values, revision);
      toasts.notify({ role: 'success', message: t('configuration.saved') });
      onSaved(saved, values);
      return SAVED;
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        onConflict();
        return refused(t('configuration.conflictTitle'));
      }
      if (isApiClientError(error) && error.fields.length > 0) {
        return itemProblems(
          error.fields.map((field) => ({ path: field.field, message: issueMessage({ code: field.code }, t, field.message) })),
        );
      }
      return refused(isApiClientError(error) ? error.message : t('configuration.saveFailed'));
    }
  };

  const dialog = (
    <ConfirmDialog
      open={confirmingItem}
      tone="neutral"
      title={t('configuration.confirmReceptionTitle')}
      message={t('configuration.confirmReceptionText')}
      confirmLabel={t('configuration.confirmSave')}
      cancelLabel={t('common.cancel')}
      closeLabel={t('common.close')}
      onCancel={() => {
        answerItem(false);
      }}
      onConfirm={() => {
        answerItem(true);
      }}
    />
  );
  return { saveItem, dialog };
}
