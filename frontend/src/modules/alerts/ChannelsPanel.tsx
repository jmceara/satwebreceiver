// SPDX-License-Identifier: GPL-3.0-or-later

import { Send, Trash2 } from 'lucide-react';
import { useCallback, useId, useState } from 'react';

import { api } from '../../api';
import {
  ALERT_SETTINGS_CHANGED_EVENT,
  ALERT_SEVERITIES,
  webhookSettingsOf,
  type AlertChannelServices,
  type AlertChannelStatus,
  type AlertDeliveryOutcome,
  type AlertSeverity,
  type WebhookSettings,
} from '../../api/alerts';
import { isApiClientError } from '../../api/errors';
import { useRequest } from '../../api/useRequest';
import { useCan } from '../../app/permissions';
import { Alert } from '../../components/Alert';
import { Badge } from '../../components/Badge';
import { Button } from '../../components/Button';
import { Card } from '../../components/Card';
import { CardBody } from '../../components/CardBody';
import { CardHeader } from '../../components/CardHeader';
import { ErrorBlock } from '../../components/ErrorBlock';
import { Field } from '../../components/Field';
import { FormGrid } from '../../components/FormGrid';
import { Icon } from '../../components/Icon';
import { Input } from '../../components/Input';
import { LoadingIndicator } from '../../components/LoadingIndicator';
import { Select } from '../../components/Select';
import { Switch } from '../../components/Switch';
import { useToast } from '../../components/toastContext';
import { useI18n } from '../../i18n/useI18n';
import { issueMessage } from '../configuration/issueMessage';

const APPLICATION_SERVICES: AlertChannelServices = { api };
const WEBHOOK = 'webhook';
/** Reasons of a failed delivery with a text; another one is shown as "could not be sent". */
const REASONS = [
  'not_configured',
  'destination_refused',
  'host_not_found',
  'connection_failed',
  'tls_failed',
  'timeout',
  'redirected',
  'rejected',
  'server_failed',
  'authentication_failed',
  'secret_unavailable',
  'failed',
] as const;

interface Draft {
  readonly enabled: boolean;
  readonly url: string;
  readonly allowPrivate: boolean;
  readonly minimumSeverity: AlertSeverity;
  readonly headerName: string;
}

const draftOf = (settings: WebhookSettings): Draft => ({ ...settings, url: settings.url ?? '' });

function bodyOf(draft: Draft): Record<string, unknown> {
  const { url, headerName, ...rest } = draft;
  return { ...rest, headerName: headerName.trim(), ...(url.trim() === '' ? {} : { url: url.trim() }) };
}

/** `smtp` when the status of the outcomes is an SMTP reply code, not an HTTP one. */
export function useReason(protocol: 'http' | 'smtp' = 'http') {
  const { t } = useI18n();
  return (outcome: AlertDeliveryOutcome) => {
    const reason = REASONS.find((code) => code === outcome.error) ?? 'failed';
    const text = t(`alerts.channels.reasons.${reason}`);
    return outcome.status === null ? text : `${text} ${t(protocol === 'smtp' ? 'alerts.channels.smtpStatus' : 'alerts.channels.httpStatus', { status: String(outcome.status) })}`;
  };
}

function WebhookForm({ settings, editable, busy, problems, onSave }: { readonly settings: WebhookSettings; readonly editable: boolean; readonly busy: boolean; readonly problems: readonly string[]; readonly onSave: (body: Record<string, unknown>) => void }) {
  const { t } = useI18n();
  const [draft, setDraft] = useState<Draft>(() => draftOf(settings));
  const update = (change: Partial<Draft>) => {
    setDraft({ ...draft, ...change });
  };
  return (
    <>
      {problems.length > 0 && (
        <Alert tone="error" title={t('alerts.channels.notSaved')}>
          <ul>
            {problems.map((problem) => (
              <li key={problem}>{problem}</li>
            ))}
          </ul>
        </Alert>
      )}
      <Switch
        label={t('alerts.channels.webhook.enabled')}
        checked={draft.enabled}
        disabled={!editable}
        onChange={(event) => {
          update({ enabled: event.target.checked });
        }}
      />
      <FormGrid>
        <Field label={t('alerts.channels.webhook.url')} help={t('alerts.channels.webhook.urlHelp')}>
          {(control) => (
            <Input
              {...control}
              type="url"
              inputMode="url"
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.url}
              onChange={(event) => {
                update({ url: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.channels.webhook.minimum')}>
          {(control) => (
            <Select
              {...control}
              disabled={!editable}
              value={draft.minimumSeverity}
              onChange={(event) => {
                update({ minimumSeverity: ALERT_SEVERITIES.find((value) => value === event.target.value) ?? draft.minimumSeverity });
              }}
            >
              {ALERT_SEVERITIES.map((severity) => (
                <option key={severity} value={severity}>
                  {t(`alerts.severity.${severity}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t('alerts.channels.webhook.header')} help={t('alerts.channels.webhook.headerHelp')}>
          {(control) => (
            <Input
              {...control}
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.headerName}
              onChange={(event) => {
                update({ headerName: event.target.value });
              }}
            />
          )}
        </Field>
      </FormGrid>
      <Switch
        label={t('alerts.channels.webhook.allowPrivate')}
        help={t('alerts.channels.webhook.allowPrivateHelp')}
        checked={draft.allowPrivate}
        disabled={!editable}
        onChange={(event) => {
          update({ allowPrivate: event.target.checked });
        }}
      />
      {editable && (
        <div className="alerts-actions alerts-add">
          <Button
            disabled={busy}
            onClick={() => {
              onSave(bodyOf(draft));
            }}
          >
            {t('alerts.channels.save')}
          </Button>
        </div>
      )}
    </>
  );
}

function Secret({ status, plain, busy, onSet, onRemove }: { readonly status: AlertChannelStatus; readonly plain: boolean; readonly busy: boolean; readonly onSet: (secret: string) => Promise<boolean>; readonly onRemove: () => void }) {
  const { t } = useI18n();
  const [secret, setSecret] = useState('');
  const state = status.secretSet === null ? 'unknown' : status.secretSet ? 'isSet' : 'notSet';
  return (
    <>
      <Field label={t('alerts.channels.secret.label')} help={t('alerts.channels.secret.help')}>
        {(control) => (
          <Input
            {...control}
            type="password"
            autoComplete="new-password"
            value={secret}
            onChange={(event) => {
              setSecret(event.target.value);
            }}
          />
        )}
      </Field>
      <p className="alerts-count">{t(`alerts.channels.secret.${state}`)}</p>
      {plain && <Alert tone="attention">{t('alerts.channels.secret.plain')}</Alert>}
      <div className="alerts-actions alerts-add">
        <Button
          variant="secondary"
          disabled={busy || secret === ''}
          onClick={() => {
            // The secret leaves the page once it is stored; a refused one stays to be corrected.
            void onSet(secret).then((stored) => {
              if (stored) setSecret('');
            });
          }}
        >
          {t('alerts.channels.secret.save')}
        </Button>
        {status.secretSet === true && (
          <Button variant="ghost" disabled={busy} onClick={onRemove}>
            <Icon icon={Trash2} />
            {t('alerts.channels.secret.remove')}
          </Button>
        )}
      </div>
    </>
  );
}

export function Status({ status }: { readonly status: AlertChannelStatus }) {
  const { t, formatNumber, formatDateTime } = useI18n();
  const reason = useReason(status.channel === 'email' ? 'smtp' : 'http');
  const { last } = status;
  return (
    <>
      <p className="alerts-count">
        {t('alerts.channels.status', {
          delivered: formatNumber(status.delivered),
          failed: formatNumber(status.failed),
          queued: formatNumber(status.queued),
          dropped: formatNumber(status.dropped),
        })}
      </p>
      {last !== null && (
        <p className="alerts-count">
          {last.delivered
            ? t('alerts.channels.lastDelivered', { time: formatDateTime(new Date(last.at), 'utc') })
            : t('alerts.channels.lastFailed', { time: formatDateTime(new Date(last.at), 'utc'), attempts: formatNumber(last.attempts), reason: reason(last) })}
        </p>
      )}
    </>
  );
}

/**
 * The delivery channels (task 318): the settings of the webhook, saved in the `alerts`
 * configuration section, its write-only secret, a test and what it did. Needs `alerts.manage`; the
 * settings also need `config.change`.
 */
export function ChannelsPanel({ services = APPLICATION_SERVICES }: { readonly services?: AlertChannelServices }) {
  const { t, translateError } = useI18n();
  const ids = useId();
  const toasts = useToast();
  const canChange = useCan('config.change');
  const load = useCallback(
    async (signal: AbortSignal) => {
      const [channels, config] = await Promise.all([services.api.getAlertChannels({ signal }), services.api.getConfig({ signal })]);
      return {
        status: channels.items.find((item) => item.channel === WEBHOOK) ?? null,
        settings: webhookSettingsOf(config.settings['alerts']),
      };
    },
    [services.api],
  );
  const request = useRequest(load);
  const { data, reload } = request;
  const [busy, setBusy] = useState(false);
  const [testing, setTesting] = useState(false);
  const [problems, setProblems] = useState<readonly string[]>([]);
  const [conflict, setConflict] = useState(false);
  const [failure, setFailure] = useState<string | null>(null);
  const [tested, setTested] = useState<AlertDeliveryOutcome | null>(null);
  const reason = useReason();

  const messageOf = (error: unknown) => (isApiClientError(error) ? translateError(error.code) : t('errors.unknown'));

  const save = async (before: WebhookSettings, webhook: Record<string, unknown>) => {
    setBusy(true);
    setProblems([]);
    setConflict(false);
    try {
      // The section is saved whole, over the rules as they are now; a channel changed by someone
      // else since it was read is not overwritten.
      const { settings, revision } = await services.api.getConfig();
      if (JSON.stringify(webhookSettingsOf(settings['alerts'])) !== JSON.stringify(before)) {
        setConflict(true);
        reload();
        return;
      }
      const section = settings['alerts'] as Record<string, unknown>;
      await services.api.saveConfigSection('alerts', { ...section, channels: { ...(section['channels'] as object), webhook } }, revision);
      toasts.notify({ role: 'success', message: t('configuration.saved') });
      window.dispatchEvent(new Event(ALERT_SETTINGS_CHANGED_EVENT));
      reload();
    } catch (error) {
      if (isApiClientError(error) && error.errorClass === 'conflict') {
        setConflict(true);
        reload();
      } else if (isApiClientError(error) && error.fields.length > 0) {
        setProblems(error.fields.map((field) => issueMessage({ code: field.code }, t, field.message)));
      } else {
        setProblems([messageOf(error)]);
      }
    } finally {
      setBusy(false);
    }
  };

  const changeSecret = async (secret: string | null): Promise<boolean> => {
    setBusy(true);
    setFailure(null);
    try {
      if (secret === null) await services.api.removeAlertChannelSecret(WEBHOOK);
      else await services.api.setAlertChannelSecret(WEBHOOK, secret);
      toasts.notify({ role: 'success', message: t(secret === null ? 'alerts.channels.secret.removed' : 'alerts.channels.secret.saved') });
      reload();
      return true;
    } catch (error) {
      setFailure(messageOf(error));
      return false;
    } finally {
      setBusy(false);
    }
  };

  const test = async () => {
    setTesting(true);
    setFailure(null);
    setTested(null);
    try {
      setTested(await services.api.testAlertChannel(WEBHOOK));
      reload();
    } catch (error) {
      setFailure(messageOf(error));
    } finally {
      setTesting(false);
    }
  };

  const status = data?.status ?? null;
  const settings = data?.settings ?? null;
  return (
    <Card>
      <CardHeader title={t('alerts.channels.title')} level={2} />
      <CardBody>
        <p className="alerts-count">{t('alerts.channels.intro')}</p>
        {request.status === 'error' && <ErrorBlock error={request.error} onRetry={reload} />}
        {request.status === 'loading' && data === null && <LoadingIndicator />}
        {status !== null && settings !== null && (
          <section aria-labelledby={`${ids}-webhook`} className="alerts-channel">
            <h3 id={`${ids}-webhook`}>
              {t('alerts.channels.webhook.title')} <Badge>{t(status.enabled ? 'alerts.channels.on' : 'alerts.channels.off')}</Badge>
            </h3>
            <p className="alerts-count">{t('alerts.channels.webhook.intro')}</p>
            {conflict && (
              <Alert tone="attention" title={t('configuration.conflictTitle')}>
                {t('alerts.channels.conflict')}
              </Alert>
            )}
            <WebhookForm
              key={JSON.stringify(settings)}
              settings={settings}
              editable={canChange}
              busy={busy}
              problems={problems}
              onSave={(body) => {
                void save(settings, body);
              }}
            />
            <Secret
              status={status}
              plain={settings.url?.startsWith('http://') === true}
              busy={busy}
              onSet={changeSecret}
              onRemove={() => {
                void changeSecret(null);
              }}
            />
            {failure !== null && <Alert tone="error">{failure}</Alert>}
            <div className="alerts-actions alerts-add">
              <Button
                variant="secondary"
                disabled={testing || !status.configured}
                onClick={() => {
                  void test();
                }}
              >
                <Icon icon={Send} />
                {t(testing ? 'alerts.channels.testing' : 'alerts.channels.test')}
              </Button>
            </div>
            <p className="alerts-count">{t('alerts.channels.testHelp')}</p>
            {tested !== null &&
              (tested.delivered ? (
                <Alert tone="success">{t('alerts.channels.testDelivered')}</Alert>
              ) : (
                <Alert tone="error" title={t('alerts.channels.testFailed')}>
                  {reason(tested)}
                </Alert>
              ))}
            <Status status={status} />
          </section>
        )}
      </CardBody>
    </Card>
  );
}
