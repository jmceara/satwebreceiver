// SPDX-License-Identifier: GPL-3.0-or-later

import { useState } from 'react';

import type { ApiClient } from '../../api/client';
import { presentApiError } from '../../api/present';
import type { SdrRemoteTest } from '../../api/types';
import { Alert } from '../../components/Alert';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Input } from '../../components/Input';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import type { TranslationKey } from '../../i18n/catalog';
import { useI18n } from '../../i18n/useI18n';
import { protocolName, useReasonText } from '../sdr/remote';
import {
  DEFAULT_PORTS,
  REMOTE_PROTOCOLS,
  SPYSERVER_FORMATS,
  rowProblem,
  type RemoteProtocol,
  type RemoteRowReason,
  type RemoteSourceRow,
} from './remoteSources';
import { streamBitsPerSecond } from './receiverAdvice';

export type RemoteSourcesApi = Pick<ApiClient, 'testRemoteSource'>;

const REASON_KEYS = {
  missingSourceId: 'configuration.parse.missingSourceId',
  duplicateSourceId: 'configuration.parse.duplicateSourceId',
  missingSourceName: 'configuration.parse.missingSourceName',
  missingHost: 'configuration.parse.missingHost',
  badPort: 'configuration.parse.badPort',
  badSeconds: 'configuration.parse.badSeconds',
} as const satisfies Record<RemoteRowReason, TranslationKey>;

/** The text of the reason a row cannot be read. */
export function useRowReasonText(): (reason: RemoteRowReason) => string {
  const { t } = useI18n();
  return (reason) => t(REASON_KEYS[reason]);
}

function isKnownProtocol(protocol: string): protocol is RemoteProtocol {
  return (REMOTE_PROTOCOLS as readonly string[]).includes(protocol);
}

/**
 * The connection of one remote receiver (task 283, ADR-034), the first part of its dialog (task 295):
 * the name, the identifier while it is new, the protocol, the address, the options of its protocol
 * only, and the times and the reconnection under *More connection options*. `rows` are all the
 * sources with this one at `index`: the identifier must be unique. The rules are the server's.
 */
export function RemoteConnectionFields({
  index,
  rows,
  problems,
  checked,
  rate = null,
  onChange,
}: {
  readonly index: number;
  readonly rows: readonly RemoteSourceRow[];
  /** The problems of the server, by their path inside the source (`host`, `options.spyserver.format`). */
  readonly problems: Readonly<Record<string, string>>;
  /** Whether the shape of the row is checked (after a first Save). */
  readonly checked: boolean;
  /** The sample rate chosen in the receiver settings: the help gives the network use of each format at it (task 296). */
  readonly rate?: number | null | undefined;
  readonly onChange: (row: RemoteSourceRow) => void;
}) {
  const { t, formatNumber } = useI18n();
  const reasonText = useRowReasonText();
  const row = rows[index] as RemoteSourceRow;
  const mbit = (format: string) => formatNumber((streamBitsPerSecond(rate ?? 0, format) ?? 0) / 1e6, { maximumFractionDigits: 1 });
  const formatHelp = [
    t('configuration.remote.formatHelp'),
    rate === null ? null : t('sdr.advice.formatUse', { small: mbit('cu8'), large: mbit('cs16') }),
    t('sdr.advice.formatChoice'),
  ]
    .filter((part) => part !== null)
    .join(' ');
  const reason = checked ? rowProblem(row, rows, index) : null;
  const server = (path: string) => problems[path];
  const set = (change: Partial<RemoteSourceRow>) => {
    onChange({ ...row, ...change });
  };
  const known = isKnownProtocol(row.protocol);
  const text = (reasons: readonly RemoteRowReason[]) => (reason !== null && reasons.includes(reason) ? reasonText(reason) : undefined);
  const switchProtocol = (protocol: RemoteProtocol) => {
    // A port still at the default of the other protocol follows the protocol; one the operator typed stays.
    const portIsDefault = Object.values(DEFAULT_PORTS).map(String).includes(row.port.trim()) || row.port === '';
    set({ protocol, ...(portIsDefault ? { port: String(DEFAULT_PORTS[protocol]) } : {}) });
  };
  const seconds = (
    key: 'connectTimeoutS' | 'inactivityTimeoutS' | 'initialIntervalS' | 'maxIntervalS',
    label: TranslationKey,
    help: TranslationKey,
    path: string,
  ) => (
    <Field label={t(label)} help={t(help)} error={server(path) ?? text(['badSeconds'])}>
      {(control) => (
        <Input
          {...control}
          type="text"
          inputMode="decimal"
          value={row[key]}
          disabled={(key === 'initialIntervalS' || key === 'maxIntervalS') && !row.reconnectEnabled}
          onChange={(event) => {
            set({ [key]: event.target.value });
          }}
        />
      )}
    </Field>
  );

  return (
    <>
      <FormGrid>
        <Field label={t('configuration.remote.name')} help={t('configuration.remote.nameHelp')} error={server('name') ?? text(['missingSourceName'])} required>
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
        <Field label={t('configuration.remote.protocol')} help={t('configuration.remote.protocolHelp')} error={server('protocol')}>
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
        <Field label={t('configuration.remote.host')} help={t('configuration.remote.hostHelp')} error={server('host') ?? text(['missingHost'])} required>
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
        <Field label={t('configuration.remote.port')} help={t('configuration.remote.portHelp')} error={server('port') ?? text(['badPort'])} required>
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
        {row.protocol === 'spyserver' && (
          <Field label={t('configuration.remote.format')} help={formatHelp} error={server('options.spyserver.format')}>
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
            {server('options.rtltcp.biasTeeFork') !== undefined && <span className="field-error">{server('options.rtltcp.biasTeeFork')}</span>}
          </div>
        )}
      </FormGrid>
      <details className="dialog-more">
        <summary>{t('configuration.receivers.moreConnection')}</summary>
        <FormGrid>
          {seconds('connectTimeoutS', 'configuration.remote.connectTimeout', 'configuration.remote.connectTimeoutHelp', 'connectTimeoutMs')}
          {seconds('inactivityTimeoutS', 'configuration.remote.inactivityTimeout', 'configuration.remote.inactivityTimeoutHelp', 'inactivityTimeoutMs')}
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
          {seconds('initialIntervalS', 'configuration.remote.initialInterval', 'configuration.remote.intervalHelp', 'reconnect.initialIntervalMs')}
          {seconds('maxIntervalS', 'configuration.remote.maxInterval', 'configuration.remote.maxIntervalHelp', 'reconnect.maxIntervalMs')}
        </FormGrid>
      </details>
      <Alert tone="attention" title={t('configuration.remote.noSecurityTitle')}>
        {t('configuration.remote.noSecurity')}
      </Alert>
    </>
  );
}

/** The outcome of the last test of one source. */
export type TestState =
  | { readonly kind: 'running' }
  | { readonly kind: 'done'; readonly result: SdrRemoteTest }
  | { readonly kind: 'refused'; readonly message: string };

/** The tests of the saved sources, by source identifier: the test opens the saved source once. */
export function useRemoteTests(api: RemoteSourcesApi) {
  const i18n = useI18n();
  const [tests, setTests] = useState<Readonly<Record<string, TestState>>>({});
  const run = (id: string) => {
    setTests((current) => ({ ...current, [id]: { kind: 'running' } }));
    api.testRemoteSource(id).then(
      (result) => {
        setTests((current) => ({ ...current, [id]: { kind: 'done', result } }));
      },
      (error: unknown) => {
        setTests((current) => ({ ...current, [id]: { kind: 'refused', message: presentApiError(error, i18n).message } }));
      },
    );
  };
  return { tests, run };
}

/** What a test of a saved source answered. */
export function RemoteTestResult({ test }: { readonly test: TestState | undefined }) {
  const { t, formatNumber } = useI18n();
  const reasonText = useReasonText(true);
  if (test === undefined || test.kind === 'running') return null;
  return (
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
                receiver: [test.result.server.manufacturer, test.result.server.model].filter((part) => part !== '').join(' '),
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
  );
}
