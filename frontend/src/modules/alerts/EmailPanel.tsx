// SPDX-License-Identifier: GPL-3.0-or-later

import { Send, Trash2 } from 'lucide-react';
import { useCallback, useId, useState } from 'react';

import { api } from '../../api';
import {
  ALERT_SETTINGS_CHANGED_EVENT,
  ALERT_SEVERITIES,
  emailSettingsOf,
  SMTP_SECURITIES,
  type AlertChannelServices,
  type AlertDeliveryOutcome,
  type AlertSeverity,
  type EmailSettings,
  type SmtpSecurity,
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
import { Status, useReason } from './ChannelsPanel';

const APPLICATION_SERVICES: AlertChannelServices = { api };
const EMAIL = 'email';

interface Draft {
  readonly enabled: boolean;
  readonly host: string;
  readonly port: string;
  readonly security: SmtpSecurity;
  readonly username: string;
  readonly from: string;
  readonly to: string;
  readonly allowPrivate: boolean;
  readonly minimumSeverity: AlertSeverity;
}

const draftOf = (settings: EmailSettings): Draft => ({
  ...settings,
  host: settings.host ?? '',
  port: String(settings.port),
  username: settings.username ?? '',
  from: settings.from ?? '',
  to: settings.to.join(', '),
});

/** The typed port; anything that is not a number goes as it is, for the station to refuse. */
const portOf = (text: string): number | string => (/^\d{1,5}$/.test(text.trim()) ? Number(text.trim()) : text.trim());

const bodyOf = (draft: Draft): Record<string, unknown> => ({
  enabled: draft.enabled,
  minimumSeverity: draft.minimumSeverity,
  allowPrivate: draft.allowPrivate,
  port: portOf(draft.port),
  security: draft.security,
  to: draft.to.split(/[\s,;]+/).filter((address) => address !== ''),
  ...(draft.host.trim() === '' ? {} : { host: draft.host.trim() }),
  ...(draft.username.trim() === '' ? {} : { username: draft.username.trim() }),
  ...(draft.from.trim() === '' ? {} : { from: draft.from.trim() }),
});

function Form({ settings, editable, busy, problems, onSave }: { readonly settings: EmailSettings; readonly editable: boolean; readonly busy: boolean; readonly problems: readonly string[]; readonly onSave: (body: Record<string, unknown>) => void }) {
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
        label={t('alerts.email.enabled')}
        checked={draft.enabled}
        disabled={!editable}
        onChange={(event) => {
          update({ enabled: event.target.checked });
        }}
      />
      <Switch
        label={t('alerts.email.allowPrivate')}
        help={t('alerts.email.allowPrivateHelp')}
        checked={draft.allowPrivate}
        disabled={!editable}
        onChange={(event) => {
          update({ allowPrivate: event.target.checked });
        }}
      />
      <FormGrid>
        <Field label={t('alerts.email.host')} help={t('alerts.email.hostHelp')}>
          {(control) => (
            <Input
              {...control}
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.host}
              onChange={(event) => {
                update({ host: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.email.security')} help={t('alerts.email.securityHelp')}>
          {(control) => (
            <Select
              {...control}
              disabled={!editable}
              value={draft.security}
              onChange={(event) => {
                update({ security: SMTP_SECURITIES.find((value) => value === event.target.value) ?? draft.security });
              }}
            >
              {SMTP_SECURITIES.map((security) => (
                <option key={security} value={security}>
                  {t(`alerts.email.securities.${security}`)}
                </option>
              ))}
            </Select>
          )}
        </Field>
        <Field label={t('alerts.email.port')} help={t('alerts.email.portHelp')}>
          {(control) => (
            <Input
              {...control}
              inputMode="numeric"
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.port}
              onChange={(event) => {
                update({ port: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.email.username')} help={t('alerts.email.usernameHelp')}>
          {(control) => (
            <Input
              {...control}
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.username}
              onChange={(event) => {
                update({ username: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.email.from')} help={t('alerts.email.fromHelp')}>
          {(control) => (
            <Input
              {...control}
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.from}
              onChange={(event) => {
                update({ from: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.email.to')} help={t('alerts.email.toHelp')}>
          {(control) => (
            <Input
              {...control}
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.to}
              onChange={(event) => {
                update({ to: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.email.minimum')}>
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
      </FormGrid>
      {editable && (
        <div className="alerts-actions alerts-add">
          <Button
            disabled={busy}
            onClick={() => {
              onSave(bodyOf(draft));
            }}
          >
            {t('alerts.email.save')}
          </Button>
        </div>
      )}
    </>
  );
}

/**
 * The e-mail channel (task 319): the SMTP server and the addresses in the `alerts` configuration section, the
 * write-only password, a test and what the channel did. Needs `alerts.manage`; the settings also need
 * `config.change`.
 */
export function EmailPanel({ services = APPLICATION_SERVICES }: { readonly services?: AlertChannelServices }) {
  const { t, translateError } = useI18n();
  const ids = useId();
  const toasts = useToast();
  const canChange = useCan('config.change');
  const load = useCallback(
    async (signal: AbortSignal) => {
      const [channels, config] = await Promise.all([services.api.getAlertChannels({ signal }), services.api.getConfig({ signal })]);
      return {
        status: channels.items.find((item) => item.channel === EMAIL) ?? null,
        settings: emailSettingsOf(config.settings['alerts']),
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
  const [password, setPassword] = useState('');
  const reason = useReason('smtp');

  const messageOf = (error: unknown) => (isApiClientError(error) ? translateError(error.code) : t('errors.unknown'));

  const save = async (before: EmailSettings, email: Record<string, unknown>) => {
    setBusy(true);
    setProblems([]);
    setConflict(false);
    try {
      const { settings, revision } = await services.api.getConfig();
      if (JSON.stringify(emailSettingsOf(settings['alerts'])) !== JSON.stringify(before)) {
        setConflict(true);
        reload();
        return;
      }
      const section = settings['alerts'] as Record<string, unknown>;
      await services.api.saveConfigSection('alerts', { ...section, channels: { ...(section['channels'] as object), email } }, revision);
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

  const changePassword = async (value: string | null) => {
    setBusy(true);
    setFailure(null);
    try {
      if (value === null) await services.api.removeAlertChannelSecret(EMAIL);
      else await services.api.setAlertChannelSecret(EMAIL, value);
      // The password leaves the page once it is stored; a refused one stays to be corrected.
      setPassword('');
      toasts.notify({ role: 'success', message: t(value === null ? 'alerts.email.passwordRemoved' : 'alerts.email.passwordSaved') });
      reload();
    } catch (error) {
      setFailure(messageOf(error));
    } finally {
      setBusy(false);
    }
  };

  const test = async () => {
    setTesting(true);
    setFailure(null);
    setTested(null);
    try {
      setTested(await services.api.testAlertChannel(EMAIL));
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
      <CardHeader title={t('alerts.email.title')} level={2} />
      <CardBody>
        <p className="alerts-count">{t('alerts.email.intro')}</p>
        {request.status === 'error' && <ErrorBlock error={request.error} onRetry={reload} />}
        {request.status === 'loading' && data === null && <LoadingIndicator />}
        {status !== null && settings !== null && (
          <section aria-labelledby={`${ids}-email`} className="alerts-channel">
            <h3 id={`${ids}-email`}>
              {t('alerts.email.title')} <Badge>{t(status.enabled ? 'alerts.channels.on' : 'alerts.channels.off')}</Badge>
            </h3>
            {conflict && (
              <Alert tone="attention" title={t('configuration.conflictTitle')}>
                {t('alerts.channels.conflict')}
              </Alert>
            )}
            <Form
              key={JSON.stringify(settings)}
              settings={settings}
              editable={canChange}
              busy={busy}
              problems={problems}
              onSave={(body) => {
                void save(settings, body);
              }}
            />
            <Field label={t('alerts.email.password')} help={t('alerts.email.passwordHelp')}>
              {(control) => (
                <Input
                  {...control}
                  type="password"
                  autoComplete="new-password"
                  value={password}
                  onChange={(event) => {
                    setPassword(event.target.value);
                  }}
                />
              )}
            </Field>
            <p className="alerts-count">{t(status.secretSet === null ? 'alerts.channels.secret.unknown' : status.secretSet ? 'alerts.email.passwordIsSet' : 'alerts.email.passwordNotSet')}</p>
            <div className="alerts-actions alerts-add">
              <Button
                variant="secondary"
                disabled={busy || password === ''}
                onClick={() => {
                  void changePassword(password);
                }}
              >
                {t('alerts.email.passwordSave')}
              </Button>
              {status.secretSet === true && (
                <Button
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    void changePassword(null);
                  }}
                >
                  <Icon icon={Trash2} />
                  {t('alerts.email.passwordRemove')}
                </Button>
              )}
            </div>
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
                {t(testing ? 'alerts.channels.testing' : 'alerts.email.test')}
              </Button>
            </div>
            <p className="alerts-count">{t('alerts.email.testHelp')}</p>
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
