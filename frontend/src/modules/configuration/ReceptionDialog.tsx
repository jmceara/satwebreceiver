// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { ItemDialog } from './ItemDialog';
import type { SaveItem } from './itemSave';
import { PipelineInstanceForm, type InstanceChoices, type InstanceLimits } from './PipelineInstanceForm';
import { rowProblem, rowsToJson, type InstanceRow, type RowReason } from './pipelineInstances';

/** The endpoints the reception form reads its choices from. */
export type InstanceApi = Pick<ApiClient, 'getPlugins' | 'getPlugin' | 'getSdrDevices' | 'getSatellites' | 'getPipelines'>;

export const ROW_REASON_KEYS = {
  missingName: 'configuration.parse.missingInstanceName',
  duplicateName: 'configuration.parse.duplicateInstanceName',
  missingPlugin: 'configuration.parse.missingPlugin',
  missingPipeline: 'configuration.parse.missingPipeline',
  missingSource: 'configuration.parse.missingSource',
  badParameter: 'configuration.parse.badParameter',
} as const satisfies Record<RowReason, TranslationKey>;

/**
 * The dialog of a new reception (task 297, ADR-035; in the Pipeline Manager since task 330): a copy
 * of the instances with this one at `index`, saved with it added; the server's problems come back to
 * its controls. Existing receptions are edited in the Settings section of the Pipeline Manager.
 */
export function ReceptionDialog({
  initial,
  index,
  limits,
  choices,
  api,
  option,
  saveItem,
  onClose,
}: {
  readonly initial: readonly InstanceRow[];
  readonly index: number;
  readonly limits: InstanceLimits;
  readonly choices: InstanceChoices;
  readonly api: Pick<ApiClient, 'getPlugin'>;
  /** The option name of `pipelines.instances` in its section (`instances`). */
  readonly option: string;
  readonly saveItem: SaveItem;
  /** Called with the name saved, or `null` when the dialog was cancelled. */
  readonly onClose: (saved: string | null) => void;
}) {
  const { t } = useI18n();
  const [rows, setRows] = useState<readonly InstanceRow[]>(initial);
  const [saving, setSaving] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [problems, setProblems] = useState<Readonly<Record<string, string>>>({});
  const row = rows[index] as InstanceRow;

  const save = async () => {
    setError(null);
    const reason = rowProblem(row, rows, index);
    if (reason !== null) {
      setError(t(ROW_REASON_KEYS[reason]));
      return;
    }
    setSaving(true);
    const result = await saveItem({ [option]: rowsToJson(rows) });
    setSaving(false);
    if (result.ok) {
      onClose(row.name.trim());
      return;
    }
    if (result.cancelled) return;
    const found = Object.values(result.details)[0] ?? {};
    setProblems(found);
    setError(result.message ?? (Object.keys(found).length > 0 ? null : t('configuration.saveFailed')));
  };

  return (
    <ItemDialog
      open
      title={t('configuration.instances.newTitle')}
      onCancel={() => {
        onClose(null);
      }}
      onSave={() => void save()}
      saving={saving}
      error={error}
    >
      <PipelineInstanceForm
        index={index}
        rows={rows}
        limits={limits}
        choices={choices}
        api={api}
        problems={problems}
        onChange={(next) => {
          setRows(rows.map((current, at) => (at === index ? next : current)));
        }}
      />
    </ItemDialog>
  );
}
