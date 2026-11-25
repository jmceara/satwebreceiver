// SPDX-License-Identifier: GPL-3.0-or-later

import { useCallback } from 'react';

import type { ApiClient } from '../../api/client';
import type { PluginDetail, PluginSummary, SatelliteList, SdrDevice, SdrDeviceList } from '../../api/types';
import { useRequest } from '../../api/useRequest';
import { Alert } from '../../components/Alert';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { ParameterFields } from '../pipeline-manager/ParameterFields';
import { addressOf, protocolName, remoteStateOf } from '../sdr/remote';
import { draftKey } from '../pipeline-manager/parameters';
import {
  DEFAULT_PASS_MARGIN_SECONDS,
  MAX_PASS_MARGIN_SECONDS,
  parameterProblems,
  pipelineOf,
  rowProblem,
  stagesOf,
  withParameterDraft,
  withParameterReset,
  withPipeline,
  withPlugin,
  type InstanceRow,
  type InstanceSource,
  type RowReason,
} from './pipelineInstances';

/** The lists the form chooses from, already read. */
export interface InstanceChoices {
  readonly plugins: readonly PluginSummary[];
  readonly devices: SdrDeviceList;
  readonly satellites: SatelliteList;
  /** The names of the raw playback files the configuration declares. */
  readonly playbackNames: readonly string[];
}

export interface InstanceLimits {
  readonly nameMaxLength: number;
}

interface PipelineInstanceFormProps {
  readonly index: number;
  readonly rows: readonly InstanceRow[];
  readonly limits: InstanceLimits;
  readonly choices: InstanceChoices;
  readonly api: Pick<ApiClient, 'getPlugin'>;
  /** The problems the server reported, by their path inside the field (`<name>.source.device`). */
  readonly problems: Readonly<Record<string, string>>;
  readonly onChange: (row: InstanceRow) => void;
}

/** One margin of the pass gate: a whole number of seconds from 0 to the maximum. */
function MarginField({
  label,
  help,
  error,
  value,
  onChange,
}: {
  readonly label: string;
  readonly help: string;
  readonly error: string | undefined;
  readonly value: number;
  readonly onChange: (seconds: number) => void;
}) {
  return (
    <Field label={label} help={help} error={error}>
      {(control) => (
        <Input
          {...control}
          type="number"
          min={0}
          max={MAX_PASS_MARGIN_SECONDS}
          step={1}
          value={value}
          onChange={(event) => {
            const seconds = Number.parseInt(event.target.value, 10);
            if (Number.isInteger(seconds)) onChange(Math.min(Math.max(seconds, 0), MAX_PASS_MARGIN_SECONDS));
          }}
        />
      )}
    </Field>
  );
}

const REASON_KEYS = {
  missingName: 'configuration.parse.missingInstanceName',
  duplicateName: 'configuration.parse.duplicateInstanceName',
  missingPlugin: 'configuration.parse.missingPlugin',
  missingPipeline: 'configuration.parse.missingPipeline',
  missingSource: 'configuration.parse.missingSource',
  badParameter: 'configuration.parse.badParameter',
} as const satisfies Record<RowReason, TranslationKey>;

const STATE_KEYS = {
  free: 'configuration.instances.deviceState.free',
  owned: 'configuration.instances.deviceState.owned',
  error: 'configuration.instances.deviceState.error',
  disconnected: 'configuration.instances.deviceState.disconnected',
} as const satisfies Record<SdrDevice['availability']['state'], TranslationKey>;

/** `device:<id>` or `file:<name>`: the value of the source select. */
const encode = (source: InstanceSource | null) => (source === null ? '' : `${source.kind}:${source.id}`);

function decode(value: string): InstanceSource | null {
  const at = value.indexOf(':');
  if (at < 0) return null;
  const kind = value.slice(0, at);
  return kind === 'device' || kind === 'file' ? { kind, id: value.slice(at + 1) } : null;
}

/** The form of one pipeline instance: every choice is read from the station, nothing is typed as code. */
export function PipelineInstanceForm({
  index,
  rows,
  limits,
  choices,
  api,
  problems,
  onChange,
}: PipelineInstanceFormProps) {
  const { t, formatNumber } = useI18n();
  const row = rows[index] as InstanceRow;
  const name = row.name.trim();
  // The problem of the entry itself (its name) is at the bare name; those of its options below it.
  const server = (path: string) => problems[path === '' ? name : name === '' ? path : `${name}.${path}`];
  const reason = rowProblem(row, rows, index);

  const loadPlugin = useCallback(
    (signal: AbortSignal): Promise<PluginDetail | null> =>
      row.plugin === '' ? Promise.resolve(null) : api.getPlugin(row.plugin, { signal }),
    [api, row.plugin],
  );
  const plugin = useRequest(loadPlugin);

  const metadata = plugin.status === 'success' ? (plugin.data?.metadata ?? null) : null;
  const pipelines = metadata?.availablePipelines ?? [];
  const pipeline = pipelineOf(pipelines, row.pipeline);
  const stages = pipeline === null ? [] : stagesOf(row, pipeline);
  const stageProblems = parameterProblems(row, stages);

  const set = (change: InstanceRow) => {
    onChange(change);
  };

  // Plugins that cannot run are listed, marked, and cannot be chosen; a stored plugin that is not
  // registered any more stays visible so the operator sees what the file says.
  const listed = choices.plugins.filter((summary) => summary.id !== null);
  const stored = row.plugin !== '' && !listed.some((summary) => summary.id === row.plugin);

  // A remote source is offered whether or not it has an entry of its own in `sdr.devices`: it is configured by being listed.
  const devices = choices.devices.devices.filter((device) => device.configured || device.remote != null);
  const storedSource = row.source !== null && !sourceKnown(row.source, devices, choices.playbackNames);

  const supported = new Set(metadata?.supportedSatellites ?? []);
  const profiles = choices.satellites.profiles.filter((view) => supported.has(view.profile.id));
  const storedSatellite = row.satellite !== '' && !profiles.some((view) => view.profile.id === row.satellite);

  const nameError = server('') ?? (reason === 'duplicateName' ? t(REASON_KEYS.duplicateName) : undefined);

  return (
    <div className="instance-form">
      <p className="field-help">{t('configuration.instances.appliesWhenSaved')}</p>
      <FormGrid>
        <Field
          label={t('configuration.instances.name')}
          help={t('configuration.instances.nameHelp', { maximum: formatNumber(limits.nameMaxLength) })}
          error={nameError}
          required
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              maxLength={limits.nameMaxLength}
              value={row.name}
              onChange={(event) => {
                set({ ...row, name: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.instances.plugin')}
          help={t('configuration.instances.pluginHelp')}
          error={server('plugin')}
          required
        >
          {(control) => (
            <Select
              {...control}
              value={row.plugin}
              onChange={(event) => {
                set(withPlugin(row, event.target.value));
              }}
            >
              <option value="">{t('configuration.instances.choosePlugin')}</option>
              {stored && (
                <option value={row.plugin}>
                  {t('configuration.instances.notInstalled', { name: row.plugin })}
                </option>
              )}
              {listed.map((summary) => (
                <option key={summary.id} value={summary.id as string} disabled={summary.state === 'error' || summary.state === 'unsupported'}>
                  {summary.state === 'error' || summary.state === 'unsupported'
                    ? t('configuration.instances.pluginUnavailable', { name: summary.name ?? (summary.id as string), state: summary.state })
                    : (summary.name ?? (summary.id as string))}
                </option>
              ))}
            </Select>
          )}
        </Field>

        {plugin.status === 'error' && (
          <div className="field field-full">
            <ErrorBlock error={plugin.error} onRetry={plugin.reload} />
          </div>
        )}
        {plugin.status === 'loading' && row.plugin !== '' && (
          <div className="field field-full">
            <LoadingIndicator />
          </div>
        )}

        <Field
          label={t('configuration.instances.pipeline')}
          help={t('configuration.instances.pipelineHelp')}
          error={server('pipeline')}
          required
        >
          {(control) => (
            <Select
              {...control}
              value={row.pipeline}
              disabled={metadata === null}
              onChange={(event) => {
                set(withPipeline(row, event.target.value));
              }}
            >
              <option value="">{t('configuration.instances.choosePipeline')}</option>
              {row.pipeline !== '' && pipeline === null && <option value={row.pipeline}>{row.pipeline}</option>}
              {pipelines.map((candidate) => (
                <option key={candidate.id} value={candidate.id}>
                  {candidate.name}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field
          label={t('configuration.instances.source')}
          help={t('configuration.instances.sourceHelp')}
          error={server('source') ?? server('source.device') ?? server('source.file')}
          required
        >
          {(control) => (
            <Select
              {...control}
              value={encode(row.source)}
              onChange={(event) => {
                set({ ...row, source: decode(event.target.value) });
              }}
            >
              <option value="">{t('configuration.instances.chooseSource')}</option>
              {storedSource && (
                <option value={encode(row.source)}>{t('configuration.instances.notDeclared', { name: row.source.id })}</option>
              )}
              {devices.length > 0 && (
                <optgroup label={t('configuration.instances.receivers')}>
                  {devices.map((device) => (
                    <option key={device.id} value={`device:${device.id}`}>
                      {device.remote != null
                        ? t('configuration.instances.remoteOption', {
                            name: device.remote.name,
                            protocol: protocolName(device.remote.protocol),
                            address: addressOf(device.remote.host, device.remote.port),
                            state: t(`sdr.remote.stateShort.${remoteStateOf(device) ?? 'idle'}`),
                          })
                        : t('configuration.instances.deviceOption', {
                            name: device.model ?? device.driver,
                            id: device.id,
                            state: t(STATE_KEYS[device.availability.state]),
                          })}
                    </option>
                  ))}
                </optgroup>
              )}
              {choices.playbackNames.length > 0 && (
                <optgroup label={t('configuration.instances.playbackFiles')}>
                  {choices.playbackNames.map((file) => (
                    <option key={file} value={`file:${file}`}>
                      {file}
                    </option>
                  ))}
                </optgroup>
              )}
            </Select>
          )}
        </Field>
        <Field
          label={t('configuration.instances.satellite')}
          help={
            metadata !== null && supported.size === 0
              ? t('configuration.instances.noSupportedSatellite')
              : t('configuration.instances.satelliteHelp')
          }
          error={server('satellite')}
        >
          {(control) => (
            <Select
              {...control}
              value={row.satellite}
              disabled={metadata === null}
              onChange={(event) => {
                set({ ...row, satellite: event.target.value });
              }}
            >
              <option value="">{t('configuration.instances.noSatellite')}</option>
              {storedSatellite && <option value={row.satellite}>{t('configuration.instances.notInstalled', { name: row.satellite })}</option>}
              {profiles.map((view) => (
                <option key={view.profile.id} value={view.profile.id}>
                  {view.profile.name}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <div className="field field-full">
          <Switch
            label={t('configuration.instances.autostart')}
            help={t('configuration.instances.autostartHelp')}
            checked={row.autostart}
            disabled={row.passGate !== null}
            onChange={(event) => {
              set({ ...row, autostart: event.target.checked });
            }}
          />
          {server('autostart') !== undefined && <span className="field-error">{server('autostart')}</span>}
        </div>
        <div className="field field-full">
          <Switch
            label={t('configuration.instances.passGate')}
            help={t('configuration.instances.passGateHelp')}
            checked={row.passGate !== null}
            onChange={(event) => {
              set(
                event.target.checked
                  ? {
                      ...row,
                      autostart: false,
                      passGate: {
                        startMarginSeconds: DEFAULT_PASS_MARGIN_SECONDS,
                        stopMarginSeconds: DEFAULT_PASS_MARGIN_SECONDS,
                        recordIq: false,
                      },
                    }
                  : { ...row, passGate: null },
              );
            }}
          />
          {server('passGate') !== undefined && <span className="field-error">{server('passGate')}</span>}
        </div>
        {row.passGate !== null && (
          <>
            <MarginField
              label={t('configuration.instances.passGateStart')}
              help={t('configuration.instances.passGateMarginHelp', { maximum: formatNumber(MAX_PASS_MARGIN_SECONDS) })}
              error={server('passGate.startMarginSeconds')}
              value={row.passGate.startMarginSeconds}
              onChange={(seconds) => {
                if (row.passGate !== null) set({ ...row, passGate: { ...row.passGate, startMarginSeconds: seconds } });
              }}
            />
            <MarginField
              label={t('configuration.instances.passGateStop')}
              help={t('configuration.instances.passGateMarginHelp', { maximum: formatNumber(MAX_PASS_MARGIN_SECONDS) })}
              error={server('passGate.stopMarginSeconds')}
              value={row.passGate.stopMarginSeconds}
              onChange={(seconds) => {
                if (row.passGate !== null) set({ ...row, passGate: { ...row.passGate, stopMarginSeconds: seconds } });
              }}
            />
            <div className="field field-full">
              <Switch
                label={t('configuration.instances.passGateRecordIq')}
                help={t('configuration.instances.passGateRecordIqHelp')}
                checked={row.passGate.recordIq}
                disabled={row.source === null || row.source.kind !== 'device'}
                onChange={(event) => {
                  if (row.passGate !== null) set({ ...row, passGate: { ...row.passGate, recordIq: event.target.checked } });
                }}
              />
              {server('passGate.recordIq') !== undefined && <span className="field-error">{server('passGate.recordIq')}</span>}
            </div>
          </>
        )}
      </FormGrid>

      {pipeline !== null && (
        <div className="instance-parameters">
          <h3 className="sdr-heading">{t('configuration.instances.parameters')}</h3>
          {stages.every((stage) => stage.parameters.length === 0) && !pipeline.stages.some((stage) => stage.parameters === null) && (
            <p className="field-help">{t('configuration.instances.noParameters')}</p>
          )}
          {stages.map((stage, at) => {
            const declared = pipeline.stages[at]?.parameters ?? null;
            if (declared === null) {
              return (
                <Alert key={stage.id} tone="attention" title={t('configuration.instances.parametersUnknownTitle', { stage: stage.id })}>
                  {t('configuration.instances.parametersUnknown')}
                </Alert>
              );
            }
            if (stage.parameters.length === 0) return null;
            return (
              <section key={stage.id} aria-label={t('pipelines.parametersOf', { stage: stage.id })}>
                <h4 className="sdr-heading">{t('pipelines.parametersOf', { stage: stage.id })}</h4>
                <ParameterFields
                  stage={stage}
                  state="Stopped"
                  drafts={Object.fromEntries(
                    stage.parameters.flatMap((parameter) => {
                      const draft = row.texts[draftKey(stage.id, parameter.key)];
                      return draft === undefined ? [] : [[draftKey(stage.id, parameter.key), draft]];
                    }),
                  )}
                  problems={stageProblems}
                  busy={false}
                  onChange={(key, draft) => {
                    const parameter = stage.parameters.find((candidate) => draftKey(stage.id, candidate.key) === key);
                    if (parameter !== undefined) set(withParameterDraft(row, stage.id, parameter, draft));
                  }}
                  onReset={(parameter) => {
                    set(withParameterReset(row, stage.id, parameter.key));
                  }}
                />
              </section>
            );
          })}
        </div>
      )}
    </div>
  );
}

function sourceKnown(
  source: InstanceSource,
  devices: readonly SdrDevice[],
  playbackNames: readonly string[],
): boolean {
  return source.kind === 'device'
    ? devices.some((device) => device.id === source.id)
    : playbackNames.includes(source.id);
}
