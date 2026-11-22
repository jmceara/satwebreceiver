// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { SdrRemoteTest } from '../../api/types';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { addressOf, protocolName, useReasonText } from '../sdr/remote';
import {
  DEFAULT_PORTS,
  ESTIMATE_DECIMATIONS,
  ESTIMATE_RATES,
  REMOTE_PROTOCOLS,
  SPYSERVER_FORMATS,
  emptyRow,
  estimateBitsPerSecond,
  rowProblem,
  sameConnectionAsSaved,
  type RemoteProtocol,
  type RemoteRowReason,
  type RemoteSourceRow,
} from './remoteSources';

export type RemoteSourcesApi = Pick<ApiClient, 'testRemoteSource'>;

interface RemoteSourcesEditorProps {
  readonly rows: readonly RemoteSourceRow[];
  readonly onChange: (rows: readonly RemoteSourceRow[]) => void;
  /** The sources as the server stores them: a test opens the saved source, never the draft. */
  readonly saved: readonly RemoteSourceRow[];
  readonly maxItems: number | null;
  /** Why a row was refused when saving was attempted, by row. */
  readonly rowErrors: Readonly<Record<number, string>>;
  /** The problems the server reported, by their path inside the field (`<row>.host`). */
  readonly problems: Readonly<Record<string, string>>;
  readonly api: RemoteSourcesApi;
}

const REASON_KEYS = {
  missingSourceId: 'configuration.parse.missingSourceId',
  duplicateSourceId: 'configuration.parse.duplicateSourceId',
  missingSourceName: 'configuration.parse.missingSourceName',
  missingHost: 'configuration.parse.missingHost',
  badPort: 'configuration.parse.badPort',
  badSeconds: 'configuration.parse.badSeconds',
} as const satisfies Record<RemoteRowReason, TranslationKey>;

/** The outcome of the last test of one source. */
type TestState =
  | { readonly kind: 'running' }
  | { readonly kind: 'done'; readonly result: SdrRemoteTest }
  | { readonly kind: 'refused'; readonly message: string };

function isKnownProtocol(protocol: string): protocol is RemoteProtocol {
  return (REMOTE_PROTOCOLS as readonly string[]).includes(protocol);
}

/** The estimate of the bandwidth for a chosen rate, marked as an estimate (ADR-034 decision 8). */
function BandwidthEstimate({ row }: { readonly row: RemoteSourceRow }) {
  const { t, formatNumber } = useI18n();
  const [rate, setRate] = useState(2_048_000);
  const [decimation, setDecimation] = useState(1);
  const spy = row.protocol === 'spyserver';
  const bits = estimateBitsPerSecond(row.protocol, rate, decimation, row.format);
  const megabits = bits / 1e6;
  return (
    <section className="remote-estimate" aria-labelledby="remote-estimate-title">
      <h4 id="remote-estimate-title" className="sdr-heading">
        {t('configuration.remote.estimateTitle')} <Badge tone="attention" dot={false}>{t('configuration.remote.estimateBadge')}</Badge>
      </h4>
      <p className="sdrm-note">{spy ? t('configuration.remote.estimateSpyserver') : t('configuration.remote.estimateRtltcp')}</p>
      <FormGrid>
        <Field label={t('configuration.remote.estimateRate')}>
          {(control) => (
            <Select
              {...control}
              value={String(rate)}
              onChange={(event) => {
                setRate(Number(event.target.value));
              }}
            >
              {ESTIMATE_RATES.map((value) => (
                <option key={value} value={value}>
                  {t('sdr.units.sps', { value: formatNumber(value) })}
                </option>
              ))}
            </Select>
          )}
        </Field>
        {spy && (
          <Field label={t('configuration.remote.estimateDecimation')}>
            {(control) => (
              <Select
                {...control}
                value={String(decimation)}
                onChange={(event) => {
                  setDecimation(Number(event.target.value));
                }}
              >
                {ESTIMATE_DECIMATIONS.map((value) => (
                  <option key={value} value={value}>
                    {value === 1 ? t('configuration.remote.noDecimation') : `1/${String(value)}`}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
      </FormGrid>
      <p role="status" className="remote-estimate-result">
        {t('configuration.remote.estimateResult', {
          mbit: formatNumber(megabits, { maximumFractionDigits: 1 }),
          mbyte: formatNumber(megabits / 8, { maximumFractionDigits: 1 }),
        })}
      </p>
    </section>
  );
}

/** The form of one remote source. */
function SourceForm({
  index,
  rows,
  problems,
  onChange,
  onClose,
}: {
  readonly index: number;
  readonly rows: readonly RemoteSourceRow[];
  readonly problems: Readonly<Record<string, string>>;
  readonly onChange: (row: RemoteSourceRow) => void;
  readonly onClose: () => void;
}) {
  const { t } = useI18n();
  const row = rows[index] as RemoteSourceRow;
  const reason = rowProblem(row, rows, index);
  const server = (path: string) => problems[`${String(index)}.${path}`];
  const set = (change: Partial<RemoteSourceRow>) => {
    onChange({ ...row, ...change });
  };
  const known = isKnownProtocol(row.protocol);
  const text = (reasons: readonly RemoteRowReason[]) =>
    reason !== null && reasons.includes(reason) ? t(REASON_KEYS[reason]) : undefined;
  const switchProtocol = (protocol: RemoteProtocol) => {
    // A port still at the default of the other protocol follows the protocol; one the operator typed stays.
    const portIsDefault = Object.values(DEFAULT_PORTS).map(String).includes(row.port.trim()) || row.port === '';
    set({ protocol, ...(portIsDefault ? { port: String(DEFAULT_PORTS[protocol]) } : {}) });
  };

  return (
    <section className="sdr-editor" aria-labelledby="remote-form-title">
      <div className="sdr-editor-head">
        <h3 id="remote-form-title" className="sdr-heading">
          {row.name.trim() === ''
            ? t('configuration.remote.newTitle')
            : t('configuration.remote.formTitle', { name: row.name.trim() })}
        </h3>
        <Button onClick={onClose}>{t('configuration.remote.done')}</Button>
      </div>
      <FormGrid>
        <Field
          label={t('configuration.remote.name')}
          help={t('configuration.remote.nameHelp')}
          error={server('name') ?? text(['missingSourceName'])}
          required
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              value={row.name}
              onChange={(event) => {
                set({ name: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.remote.id')}
          help={row.fresh ? t('configuration.remote.idHelp') : t('configuration.remote.idFixed')}
          error={server('id') ?? text(['missingSourceId', 'duplicateSourceId'])}
          required
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              value={row.id}
              readOnly={!row.fresh}
              onChange={(event) => {
                set({ id: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.remote.protocol')}
          help={t('configuration.remote.protocolHelp')}
          error={server('protocol')}
        >
          {(control) => (
            <Select
              {...control}
              value={row.protocol}
              onChange={(event) => {
                const protocol = event.target.value;
                if (isKnownProtocol(protocol)) switchProtocol(protocol);
              }}
            >
              {!known && <option value={row.protocol}>{row.protocol}</option>}
              {REMOTE_PROTOCOLS.map((protocol) => (
                <option key={protocol} value={protocol}>
                  {protocolName(protocol)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field
          label={t('configuration.remote.host')}
          help={t('configuration.remote.hostHelp')}
          error={server('host') ?? text(['missingHost'])}
          required
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              autoComplete="off"
              spellCheck={false}
              value={row.host}
              onChange={(event) => {
                set({ host: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.remote.port')}
          help={t('configuration.remote.portHelp')}
          error={server('port') ?? text(['badPort'])}
          required
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              inputMode="numeric"
              value={row.port}
              onChange={(event) => {
                set({ port: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.remote.connectTimeout')}
          help={t('configuration.remote.connectTimeoutHelp')}
          error={server('connectTimeoutMs') ?? text(['badSeconds'])}
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              inputMode="decimal"
              value={row.connectTimeoutS}
              onChange={(event) => {
                set({ connectTimeoutS: event.target.value });
              }}
            />
          )}
        </Field>
        <Field
          label={t('configuration.remote.inactivityTimeout')}
          help={t('configuration.remote.inactivityTimeoutHelp')}
          error={server('inactivityTimeoutMs')}
        >
          {(control) => (
            <Input
              {...control}
              type="text"
              inputMode="decimal"
              value={row.inactivityTimeoutS}
              onChange={(event) => {
                set({ inactivityTimeoutS: event.target.value });
              }}
            />
          )}
        </Field>
        <div className="field field-full">
          <Switch
            label={t('configuration.remote.reconnect')}
            help={t('configuration.remote.reconnectHelp')}
            checked={row.reconnectEnabled}
            onChange={(event) => {
              set({ reconnectEnabled: event.target.checked });
            }}
          />
          {server('reconnect.enabled') !== undefined && <span className="field-error">{server('reconnect.enabled')}</span>}
        </div>
        {row.reconnectEnabled && (
          <>
            <Field
              label={t('configuration.remote.initialInterval')}
              help={t('configuration.remote.intervalHelp')}
              error={server('reconnect.initialIntervalMs')}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="decimal"
                  value={row.initialIntervalS}
                  onChange={(event) => {
                    set({ initialIntervalS: event.target.value });
                  }}
                />
              )}
            </Field>
            <Field
              label={t('configuration.remote.maxInterval')}
              help={t('configuration.remote.maxIntervalHelp')}
              error={server('reconnect.maxIntervalMs')}
            >
              {(control) => (
                <Input
                  {...control}
                  type="text"
                  inputMode="decimal"
                  value={row.maxIntervalS}
                  onChange={(event) => {
                    set({ maxIntervalS: event.target.value });
                  }}
                />
              )}
            </Field>
          </>
        )}
        {row.protocol === 'rtltcp' && (
          <div className="field field-full">
            <Switch
              label={t('configuration.remote.biasTeeFork')}
              help={t('configuration.remote.biasTeeForkHelp')}
              checked={row.biasTeeFork}
              onChange={(event) => {
                set({ biasTeeFork: event.target.checked });
              }}
            />
            {server('options.rtltcp.biasTeeFork') !== undefined && (
              <span className="field-error">{server('options.rtltcp.biasTeeFork')}</span>
            )}
          </div>
        )}
        {row.protocol === 'spyserver' && (
          <Field
            label={t('configuration.remote.format')}
            help={t('configuration.remote.formatHelp')}
            error={server('options.spyserver.format')}
          >
            {(control) => (
              <Select
                {...control}
                value={row.format}
                onChange={(event) => {
                  set({ format: event.target.value });
                }}
              >
                {!(SPYSERVER_FORMATS as readonly string[]).includes(row.format) && <option value={row.format}>{row.format}</option>}
                {SPYSERVER_FORMATS.map((format) => (
                  <option key={format} value={format}>
                    {t(`configuration.remote.formats.${format}`)}
                  </option>
                ))}
              </Select>
            )}
          </Field>
        )}
      </FormGrid>
      <BandwidthEstimate row={row} />
    </section>
  );
}

/**
 * The editor of `sdr.remoteSources` (task 283, ADR-034): the receivers served over the network, as a table with add,
 * edit, remove (confirmed) and test, and a form for the one being edited with the options of its protocol only, the
 * reconnection policy and the estimated bandwidth. The rules are the server's, which answers with the problems by
 * control; the test opens the saved source once and says what the server greets with, or why it could not be reached.
 */
export function RemoteSourcesEditor({ rows, onChange, saved, maxItems, rowErrors, problems, api }: RemoteSourcesEditorProps) {
  const i18n = useI18n();
  const { t, formatNumber } = i18n;
  const reasonText = useReasonText(true);
  const mayTest = useCan('config.change');
  const [editing, setEditing] = useState<number | null>(null);
  const [removing, setRemoving] = useState<number | null>(null);
  const [tests, setTests] = useState<Readonly<Record<string, TestState>>>({});
  const full = maxItems !== null && rows.length >= maxItems;
  const hasProblem = (index: number) => Object.keys(problems).some((key) => key.startsWith(`${String(index)}.`));

  const runTest = (row: RemoteSourceRow) => {
    const id = row.id.trim();
    setTests((current) => ({ ...current, [id]: { kind: 'running' } }));
    api.testRemoteSource(id).then(
      (result) => {
        setTests((current) => ({ ...current, [id]: { kind: 'done', result } }));
      },
      (error: unknown) => {
        setTests((current) => ({
          ...current,
          [id]: { kind: 'refused', message: presentApiError(error, i18n).message },
        }));
      },
    );
  };

  return (
    <div className="playback-files remote-sources">
      <p className="sdr-note">{t('configuration.remote.intro')}</p>
      <Alert tone="attention" title={t('configuration.remote.noSecurityTitle')}>
        {t('configuration.remote.noSecurity')}
      </Alert>
      {rows.length === 0 ? (
        <p className="sdr-unavailable">{t('configuration.remote.empty')}</p>
      ) : (
        <div className="playback-scroll">
          <table className="playback-table">
            <caption className="visually-hidden">{t('configuration.remote.caption')}</caption>
            <thead>
              <tr>
                <th scope="col">{t('configuration.remote.name')}</th>
                <th scope="col">{t('configuration.remote.protocol')}</th>
                <th scope="col">{t('configuration.remote.address')}</th>
                <th scope="col">{t('configuration.remote.actions')}</th>
              </tr>
            </thead>
            <tbody>
              {rows.map((row, index) => {
                const error = rowErrors[index] ?? (hasProblem(index) ? t('configuration.parse.rowProblems') : undefined);
                const id = row.id.trim();
                const test = tests[id];
                const current = sameConnectionAsSaved(row, saved);
                const label = row.name.trim() === '' ? row.id : row.name;
                return (
                  <tr key={index} className={error === undefined ? undefined : 'has-error'}>
                    <th scope="row">
                      {row.name === '' ? '—' : row.name}
                      {error !== undefined && <span className="field-error">{error}</span>}
                    </th>
                    <td>{protocolName(row.protocol)}</td>
                    <td className="playback-path">
                      <code>{row.host === '' ? '—' : addressOf(row.host.trim(), Number(row.port) || 0)}</code>
                    </td>
                    <td>
                      <div className="sdr-card-actions">
                        <Button
                          aria-label={t('configuration.remote.editSource', { name: label })}
                          onClick={() => {
                            setEditing(index);
                          }}
                        >
                          {t('sdr.card.edit')}
                        </Button>
                        {mayTest && (
                          <Button
                            aria-label={t('configuration.remote.testSource', { name: label })}
                            disabled={!current || test?.kind === 'running'}
                            title={current ? undefined : t('configuration.remote.testSaveFirst')}
                            onClick={() => {
                              runTest(row);
                            }}
                          >
                            {test?.kind === 'running' ? t('configuration.remote.testing') : t('configuration.remote.test')}
                          </Button>
                        )}
                        <Button
                          variant="danger"
                          aria-label={t('configuration.remote.removeSource', { name: label })}
                          onClick={() => {
                            setRemoving(index);
                          }}
                        >
                          {t('sdr.configured.remove')}
                        </Button>
                      </div>
                      {test !== undefined && test.kind !== 'running' && (
                        <div role="status" className="remote-test-result">
                          {test.kind === 'refused' && (
                            <Alert tone="error" title={t('configuration.remote.testRefused')}>
                              {test.message}
                            </Alert>
                          )}
                          {test.kind === 'done' && test.result.ok && (
                            <Alert tone="info" title={t('configuration.remote.testOk', { ms: formatNumber(test.result.elapsedMs) })}>
                              {test.result.server === null
                                ? t('configuration.remote.testNoReceiver')
                                : t('configuration.remote.testReceiver', {
                                    receiver: [test.result.server.manufacturer, test.result.server.model]
                                      .filter((part) => part !== '')
                                      .join(' '),
                                    serial: test.result.server.serial ?? t('sdr.card.noSerial'),
                                  })}
                            </Alert>
                          )}
                          {test.kind === 'done' && !test.result.ok && (
                            <Alert tone="error" title={t('configuration.remote.testFailed')}>
                              {reasonText(test.result.reason) ?? t('sdr.reason.unknown')}
                            </Alert>
                          )}
                        </div>
                      )}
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
            onChange([...rows, emptyRow(rows)]);
            setEditing(rows.length);
          }}
        >
          {t('configuration.remote.add')}
        </Button>
        {full && <span className="field-help">{t('configuration.remote.full', { maximum: formatNumber(maxItems) })}</span>}
      </div>
      <p className="field-help">{t('configuration.remote.appliesWhenSaved')}</p>

      {editing !== null && editing < rows.length && (
        <SourceForm
          key={editing}
          index={editing}
          rows={rows}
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
        title={t('configuration.remote.removeTitle')}
        message={t('configuration.remote.removeText', { name: removing === null ? '' : (rows[removing]?.name ?? '') })}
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
