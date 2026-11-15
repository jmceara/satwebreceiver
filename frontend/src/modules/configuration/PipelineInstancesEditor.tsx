// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback, useState } from 'react';

import type { ApiClient } from '../../api/client';
import type { SocketClient } from '../../api/socket';
import type { PipelineSummary } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { ErrorBlock } from '../../components/ErrorBlock';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { useI18n } from '../../i18n/useI18n';
import { isActive } from '../pipeline-manager/parameters';
import { PipelineStateBadge } from '../pipeline-manager/PipelineState';
import { usePipelines } from '../pipeline-manager/usePipelines';
import { PipelineInstanceForm, type InstanceLimits } from './PipelineInstanceForm';
import { DEFAULT_NAME_LENGTH, duplicateRow, emptyRow, type InstanceRow } from './pipelineInstances';

/** The endpoints the editor reads its choices from. */
export type InstanceApi = Pick<
  ApiClient,
  'getPlugins' | 'getPlugin' | 'getSdrDevices' | 'getSatellites' | 'getPipelines'
>;

interface PipelineInstancesEditorProps {
  readonly rows: readonly InstanceRow[];
  readonly onChange: (rows: readonly InstanceRow[]) => void;
  /** The most instances the server accepts, and the longest name. */
  readonly maxItems: number | null;
  readonly nameMaxLength: number | null;
  /** Why a row was refused when saving was attempted, by row. */
  readonly rowErrors: Readonly<Record<number, string>>;
  /** The problems the server reported, by their path inside the field (`<name>.plugin`). */
  readonly problems: Readonly<Record<string, string>>;
  /** The names of the raw playback files the configuration declares. */
  readonly playbackNames: readonly string[];
  readonly api: InstanceApi;
  /** The channel that carries the state of the instances, so a saved reception shows its state without reopening. */
  readonly socket: Pick<SocketClient, 'subscribe'>;
  /** Open the form of a new instance as soon as the editor appears ("New reception"). */
  readonly startNew?: boolean | undefined;
}

/**
 * The editor of `pipelines.instances` (ADR-018, task 207): a table of the declared instances with
 * add, edit, duplicate and remove, and a guided form for the one being edited. Plugins, pipelines,
 * receivers, playback files, satellites and parameters are chosen from lists the station supplies;
 * while a list loads or fails its standard state is shown. The rules are the server's.
 */
export function PipelineInstancesEditor({
  rows,
  onChange,
  maxItems,
  nameMaxLength,
  rowErrors,
  problems,
  playbackNames,
  api,
  socket,
  startNew,
}: PipelineInstancesEditorProps) {
  const { t, formatNumber } = useI18n();
  const loadPlugins = useCallback((signal: AbortSignal) => api.getPlugins({ signal }), [api]);
  const loadDevices = useCallback((signal: AbortSignal) => api.getSdrDevices({ signal }), [api]);
  const loadSatellites = useCallback((signal: AbortSignal) => api.getSatellites({ signal }), [api]);
  const plugins = useRequest(loadPlugins);
  const devices = useRequest(loadDevices);
  const satellites = useRequest(loadSatellites);
  const running = usePipelines({ api, socket });

  const [editing, setEditing] = useState<number | null>(null);
  const [removing, setRemoving] = useState<number | null>(null);
  const [refused, setRefused] = useState<string | null>(null);
  const [opened, setOpened] = useState(false);

  const limits: InstanceLimits = { nameMaxLength: nameMaxLength ?? DEFAULT_NAME_LENGTH };
  const full = maxItems !== null && rows.length >= maxItems;

  // A "New reception" request opens the form once, when the lists it needs are ready.
  const ready =
    plugins.status === 'success' && devices.status === 'success' && satellites.status === 'success' && running.status === 'ready';
  if (startNew === true && ready && !opened) {
    setOpened(true);
    if (!full) {
      onChange([...rows, emptyRow()]);
      setEditing(rows.length);
    }
  }

  const failed = [plugins, devices, satellites, running].find((request) => request.status === 'error');
  if (failed?.status === 'error') {
    return <ErrorBlock error={failed.error} onRetry={failed.reload} />;
  }
  if (!ready) return <LoadingIndicator />;

  const states = new Map<string, PipelineSummary>(running.list.instances.map((instance) => [instance.name, instance]));
  const stateOf = (row: InstanceRow) => states.get(row.name.trim());
  const hasProblem = (row: InstanceRow) =>
    Object.keys(problems).some((key) => key === row.name.trim() || key.startsWith(`${row.name.trim()}.`));

  const sourceText = (row: InstanceRow) =>
    row.source === null ? '—' : row.source.kind === 'device' ? row.source.id : `${row.source.id} (${t('configuration.instances.file')})`;

  const askRemove = (index: number) => {
    const row = rows[index] as InstanceRow;
    const state = stateOf(row)?.state.name;
    if (state !== undefined && isActive(state)) {
      setRefused(row.name.trim());
      return;
    }
    setRefused(null);
    setRemoving(index);
  };

  return (
    <div className="playback-files">
      {refused !== null && (
        <Alert tone="attention" title={t('configuration.instances.removeRefusedTitle')}>
          {t('configuration.instances.removeRefused', { name: refused })}
        </Alert>
      )}
      {rows.length === 0 ? (
        <p className="sdr-unavailable">{t('configuration.instances.empty')}</p>
      ) : (
        <div className="playback-scroll">
          <table className="playback-table">
            <caption className="visually-hidden">{t('configuration.instances.caption')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('configuration.instances.name')}</th>
                <th scope="col">{t('configuration.instances.chain')}</th>
                <th scope="col">{t('configuration.instances.source')}</th>
                <th scope="col">{t('configuration.instances.satellite')}</th>
                <th scope="col">{t('configuration.instances.autostart')}</th>
                <th scope="col">{t('configuration.instances.state')}</th>
                <th scope="col">{t('configuration.instances.actions')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, index) => {
                const error = rowErrors[index] ?? (hasProblem(row) ? t('configuration.parse.rowProblems') : undefined);
                const summary = stateOf(row);
                return (
                  <tr key={index} className={error === undefined ? undefined : 'has-error'}>
                    <th scope="row">
                      {row.name === '' ? '—' : row.name}
                      {error !== undefined && <span className="field-error">{error}</span>}
                    </th>
                    <td>{row.plugin === '' ? '—' : t('pipelines.chain', { plugin: row.plugin, pipeline: row.pipeline === '' ? '—' : row.pipeline })}</td>
                    <td className="playback-path">{sourceText(row)}</td>
                    <td>{row.satellite === '' ? t('configuration.instances.noSatellite') : row.satellite}</td>
                    <td>{row.autostart ? t('configuration.instances.yes') : t('configuration.instances.no')}</td>
                    <td>
                      {summary === undefined ? (
                        t('configuration.instances.notApplied')
                      ) : (
                        <>
                          <PipelineStateBadge state={summary.state} />
                          {summary.restartNeeded === true && <Badge tone="attention">{t('pipelines.restartNeeded')}</Badge>}
                        </>
                      )}
                    </td>
                    <td>
                      <div className="sdr-card-actions">
                        <Button
                          aria-label={t('configuration.instances.editInstance', { name: row.name })}
                          onClick={() => {
                            setEditing(index);
                          }}
                        >
                          {t('sdr.card.edit')}
                        </Button>
                        <Button
                          disabled={full}
                          aria-label={t('configuration.instances.duplicateInstance', { name: row.name })}
                          onClick={() => {
                            onChange([...rows, duplicateRow(row, rows, limits.nameMaxLength)]);
                            setEditing(rows.length);
                          }}
                        >
                          {t('configuration.instances.duplicate')}
                        </Button>
                        <Button
                          variant="danger"
                          aria-label={t('configuration.instances.removeInstance', { name: row.name })}
                          onClick={() => {
                            askRemove(index);
                          }}
                        >
                          {t('sdr.configured.remove')}
                        </Button>
                      </div>
                    </td>
                  </tr>
                );
              })}
            </tbody>
          </table>
        </div>
      )}
      <div className="structured-actions">
        <Button
          disabled={full}
          onClick={() => {
            onChange([...rows, emptyRow()]);
            setEditing(rows.length);
          }}
        >
          {t('configuration.instances.add')}
        </Button>
        {full && <span className="field-help">{t('configuration.instances.full', { maximum: formatNumber(maxItems) })}</span>}
      </div>

      {editing !== null && editing < rows.length && (
        <PipelineInstanceForm
          key={editing}
          index={editing}
          rows={rows}
          limits={limits}
          choices={{
            plugins: plugins.data.plugins,
            devices: devices.data,
            satellites: satellites.data,
            playbackNames,
          }}
          api={api}
          problems={problems}
          onChange={(row) => {
            onChange(rows.map((current, index) => (index === editing ? row : current)));
          }}
          onClose={() => {
            setEditing(null);
          }}
        />
      )}

      <ConfirmDialog
        open={removing !== null}
        title={t('configuration.instances.removeTitle')}
        message={t('configuration.instances.removeText', { name: removing === null ? '' : (rows[removing]?.name ?? '') })}
        confirmLabel={t('sdr.configured.remove')}
        cancelLabel={t('common.cancel')}
        closeLabel={t('common.close')}
        onCancel={() => {
          setRemoving(null);
        }}
        onConfirm={() => {
          if (removing !== null) {
            onChange(rows.filter((_, index) => index !== removing));
            setEditing((current) => (current === null || current === removing ? null : current > removing ? current - 1 : current));
          }
          setRemoving(null);
        }}
      />
    </div>
  );
}
