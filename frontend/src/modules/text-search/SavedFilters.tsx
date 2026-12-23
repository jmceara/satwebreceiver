// SPDX-License-Identifier: GPL-3.0-or-later

import { Pencil, Save, SaveAll, Trash2 } from 'lucide-react';
import { useCallback, useId, useState, type SyntheticEvent } from 'react';

import { presentApiError } from '../../api/present';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { Modal } from '../../components/Modal';
import { Select } from '../../components/Select';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import type { SavedFilter, SavedFilterBody, TextSearchApi } from './textSearchApi';

type NameDialog = { readonly mode: 'saveAs' | 'rename' };

interface SavedFiltersProps {
  readonly api: Pick<TextSearchApi, 'listSaved' | 'createSaved' | 'updateSaved' | 'deleteSaved'>;
  readonly source: string;
  /** The identifier of the saved filter the view came from. */
  readonly selected: number | null;
  /** What a save stores: the filter, columns, sort and page size on screen (without a name). */
  readonly current: () => Omit<SavedFilterBody, 'name' | 'source'>;
  /** The most saved filters a user may have. */
  readonly limit: number;
  readonly onLoad: (saved: SavedFilter) => void;
  readonly onSelect: (id: number | null) => void;
}

/**
 * The saved filters of the signed-in user (task 379): a list to load one from, and save, save as,
 * rename and delete (with a confirmation). A name already taken or the limit of saved filters is
 * said in the dialog, with the text of the server's code, and nothing is lost.
 */
export function SavedFilters({ api, source, selected, current, limit, onLoad, onSelect }: SavedFiltersProps) {
  const i18n = useI18n();
  const { t } = i18n;
  const toasts = useToast();
  const ids = useId();
  const load = useCallback((signal: AbortSignal) => api.listSaved({ signal }), [api]);
  const list = useRequest(load);
  const { reload } = list;
  const [dialog, setDialog] = useState<NameDialog | null>(null);
  const [name, setName] = useState('');
  const [failure, setFailure] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [deleting, setDeleting] = useState(false);
  const all = (list.data ?? []).filter((f) => f.source === source);
  const chosen = all.find((f) => f.id === selected) ?? null;

  const fail = (error: unknown) => {
    setFailure(presentApiError(error, i18n).message);
  };
  const open = (mode: NameDialog['mode']) => {
    setName(mode === 'rename' && chosen !== null ? chosen.name : '');
    setFailure(null);
    setDialog({ mode });
  };
  const submit = (event: SyntheticEvent) => {
    event.preventDefault();
    if (dialog === null || name.trim() === '' || busy) return;
    setBusy(true);
    setFailure(null);
    const trimmed = name.trim();
    const body: SavedFilterBody = { ...current(), name: trimmed, source };
    const done = (saved: SavedFilter) => {
      setBusy(false);
      setDialog(null);
      onSelect(saved.id);
      reload();
      toasts.notify({ role: 'success', message: t('textSearch.saved.saved', { name: saved.name }) });
    };
    const failed = (error: unknown) => {
      setBusy(false);
      fail(error);
    };
    if (dialog.mode === 'rename' && chosen !== null) {
      // A rename keeps what the filter stores: it is the stored definition that is sent back.
      const stored: SavedFilterBody = {
        name: trimmed,
        source,
        ...(chosen.definition.filter === null ? {} : { filter: chosen.definition.filter }),
        ...(chosen.definition.columns === null ? {} : { columns: chosen.definition.columns }),
        sort: chosen.definition.sort,
        ...(chosen.definition.pageSize === null ? {} : { pageSize: chosen.definition.pageSize }),
      };
      api.updateSaved(chosen.id, stored).then(done, failed);
    } else {
      api.createSaved(body).then(done, failed);
    }
  };
  const save = () => {
    if (chosen === null) return;
    setBusy(true);
    api.updateSaved(chosen.id, { ...current(), name: chosen.name, source }).then(
      (saved) => {
        setBusy(false);
        reload();
        toasts.notify({ role: 'success', message: t('textSearch.saved.updated', { name: saved.name }) });
      },
      (error: unknown) => {
        setBusy(false);
        toasts.notify({ role: 'error', message: presentApiError(error, i18n).message });
      },
    );
  };
  const remove = () => {
    if (chosen === null) return;
    setDeleting(false);
    api.deleteSaved(chosen.id).then(
      () => {
        onSelect(null);
        reload();
        toasts.notify({ role: 'success', message: t('textSearch.saved.deleted', { name: chosen.name }) });
      },
      (error: unknown) => {
        toasts.notify({ role: 'error', message: presentApiError(error, i18n).message });
      },
    );
  };

  return (
    <div className="ts-saved" role="group" aria-label={t('textSearch.saved.title')}>
      <label htmlFor={`${ids}-list`}>{t('textSearch.saved.title')}</label>
      <Select
        id={`${ids}-list`}
        value={chosen === null ? '' : String(chosen.id)}
        onChange={(event) => {
          const found = all.find((f) => String(f.id) === event.target.value);
          if (found === undefined) onSelect(null);
          else onLoad(found);
        }}
      >
        <option value="">{all.length === 0 ? t('textSearch.saved.none') : t('textSearch.saved.choose')}</option>
        {all.map((f) => (
          <option key={f.id} value={f.id}>
            {f.name}
          </option>
        ))}
      </Select>
      {list.status === 'error' && <span className="ts-saved-error">{t('textSearch.saved.loadFailed')}</span>}
      <Button size="small" disabled={chosen === null || busy} onClick={save}>
        <Icon icon={Save} />
        {t('textSearch.saved.save')}
      </Button>
      <Button
        size="small"
        disabled={busy || all.length >= limit}
        title={all.length >= limit ? t('textSearch.saved.limit', { count: limit }) : undefined}
        onClick={() => {
          open('saveAs');
        }}
      >
        <Icon icon={SaveAll} />
        {t('textSearch.saved.saveAs')}
      </Button>
      <Button
        size="small"
        disabled={chosen === null || busy}
        onClick={() => {
          open('rename');
        }}
      >
        <Icon icon={Pencil} />
        {t('textSearch.saved.rename')}
      </Button>
      <Button
        size="small"
        variant="danger"
        disabled={chosen === null || busy}
        onClick={() => {
          setDeleting(true);
        }}
      >
        <Icon icon={Trash2} />
        {t('textSearch.saved.delete')}
      </Button>
      <Modal
        open={dialog !== null}
        size="small"
        title={dialog?.mode === 'rename' ? t('textSearch.saved.renameTitle') : t('textSearch.saved.saveAsTitle')}
        closeLabel={t('common.close')}
        onClose={() => {
          setDialog(null);
        }}
        footer={
          <>
            <Button
              onClick={() => {
                setDialog(null);
              }}
            >
              {t('common.cancel')}
            </Button>
            <Button variant="primary" type="submit" form={`${ids}-form`} disabled={busy || name.trim() === ''}>
              {t('common.save')}
            </Button>
          </>
        }
      >
        <form id={`${ids}-form`} onSubmit={submit}>
          <label htmlFor={`${ids}-name`} className="field-label">
            {t('textSearch.saved.name')}
          </label>
          <Input
            id={`${ids}-name`}
            data-autofocus
            maxLength={80}
            value={name}
            onChange={(event) => {
              setName(event.target.value);
            }}
          />
          {failure !== null && (
            <Alert tone="error">
              <span>{failure}</span>
            </Alert>
          )}
        </form>
      </Modal>
      <ConfirmDialog
        open={deleting}
        title={t('textSearch.saved.deleteTitle')}
        message={t('textSearch.saved.deleteText', { name: chosen?.name ?? '' })}
        confirmLabel={t('common.delete')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onConfirm={remove}
        onCancel={() => {
          setDeleting(false);
        }}
      />
    </div>
  );
}
