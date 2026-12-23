// SPDX-License-Identifier: GPL-3.0-or-later

import { Send, Trash2 } from 'lucide-react';
import { useCallback, useId, useState } from 'react';

import { api } from '../../api';
import {
  ALERT_SETTINGS_CHANGED_EVENT,
  ALERT_SEVERITIES,
  telegramSettingsOf,
  type AlertChannelServices,
  type AlertDeliveryOutcome,
  type AlertSeverity,
  type TelegramSettings,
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
const TELEGRAM = 'telegram';

interface Draft {
  readonly enabled: boolean;
  readonly chatId: string;
  readonly minimumSeverity: AlertSeverity;
}

const draftOf = (settings: TelegramSettings): Draft => ({ ...settings, chatId: settings.chatId ?? '' });

const bodyOf = (draft: Draft): Record<string, unknown> => ({
  enabled: draft.enabled,
  minimumSeverity: draft.minimumSeverity,
  ...(draft.chatId.trim() === '' ? {} : { chatId: draft.chatId.trim() }),
});

function Form({ settings, editable, busy, problems, onSave }: { readonly settings: TelegramSettings; readonly editable: boolean; readonly busy: boolean; readonly problems: readonly string[]; readonly onSave: (body: Record<string, unknown>) => void }) {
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
        label={t('alerts.telegram.enabled')}
        checked={draft.enabled}
        disabled={!editable}
        onChange={(event) => {
          update({ enabled: event.target.checked });
        }}
      />
      <FormGrid>
        <Field label={t('alerts.telegram.chat')} help={t('alerts.telegram.chatHelp')}>
          {(control) => (
            <Input
              {...control}
              autoComplete="off"
              spellCheck={false}
              disabled={!editable}
              value={draft.chatId}
              onChange={(event) => {
                update({ chatId: event.target.value });
              }}
            />
          )}
        </Field>
        <Field label={t('alerts.telegram.minimum')}>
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
            {t('alerts.telegram.save')}
          </Button>
        </div>
      )}
    </>
  );
}

/**
 * The Telegram channel (task 320): the chat in the `alerts` configuration section, the write-only
 * token, a test and what the channel did. The host is fixed by the application. Needs
 * `alerts.manage`; the settings also need `config.change`.
 */
export function TelegramPanel({ services = APPLICATION_SERVICES }: { readonly services?: AlertChannelServices }) {
  const { t, translateError } = useI18n();
  const ids = useId();
  const toasts = useToast();
  const canChange = useCan('config.change');
  const load = useCallback(
    async (signal: AbortSignal) => {
      const [channels, config] = await Promise.all([services.api.getAlertChannels({ signal }), services.api.getConfig({ signal })]);
      return {
        status: channels.items.find((item) => item.channel === TELEGRAM) ?? null,
        settings: telegramSettingsOf(config.settings['alerts']),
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
  const [token, setToken] = useState('');
  const reason = useReason();

  const messageOf = (error: unknown) => (isApiClientError(error) ? translateError(error.code) : t('errors.unknown'));

  const save = async (before: TelegramSettings, telegram: Record<string, unknown>) => {
    setBusy(true);
    setProblems([]);
    setConflict(false);
    try {
      const { settings, revision } = await services.api.getConfig();
      if (JSON.stringify(telegramSettingsOf(settings['alerts'])) !== JSON.stringify(before)) {
        setConflict(true);
        reload();
        return;
      }
      const section = settings['alerts'] as Record<string, unknown>;
      await services.api.saveConfigSection('alerts', { ...section, channels: { ...(section['channels'] as object), telegram } }, revision);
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

  const changeToken = async (value: string | null) => {
    setBusy(true);
    setFailure(null);
    try {
      if (value === null) await services.api.removeAlertChannelSecret(TELEGRAM);
      else await services.api.setAlertChannelSecret(TELEGRAM, value);
      // The token leaves the page once it is stored; a refused one stays to be corrected.
      setToken('');
      toasts.notify({ role: 'success', message: t(value === null ? 'alerts.telegram.tokenRemoved' : 'alerts.telegram.tokenSaved') });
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
      setTested(await services.api.testAlertChannel(TELEGRAM));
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
      <CardHeader title={t('alerts.telegram.title')} level={2} />
      <CardBody>
        <p className="alerts-count">{t('alerts.telegram.intro')}</p>
        {request.status === 'error' && <ErrorBlock error={request.error} onRetry={reload} />}
        {request.status === 'loading' && data === null && <LoadingIndicator />}
        {status !== null && settings !== null && (
          <section aria-labelledby={`${ids}-telegram`} className="alerts-channel">
            <h3 id={`${ids}-telegram`}>
              {t('alerts.telegram.title')} <Badge>{t(status.enabled ? 'alerts.channels.on' : 'alerts.channels.off')}</Badge>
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
            <Field label={t('alerts.telegram.token')} help={t('alerts.telegram.tokenHelp')}>
              {(control) => (
                <Input
                  {...control}
                  type="password"
                  autoComplete="new-password"
                  value={token}
                  onChange={(event) => {
                    setToken(event.target.value);
                  }}
                />
              )}
            </Field>
            <p className="alerts-count">{t(status.secretSet === null ? 'alerts.channels.secret.unknown' : status.secretSet ? 'alerts.telegram.tokenIsSet' : 'alerts.telegram.tokenNotSet')}</p>
            <div className="alerts-actions alerts-add">
              <Button
                variant="secondary"
                disabled={busy || token === ''}
                onClick={() => {
                  void changeToken(token);
                }}
              >
                {t('alerts.telegram.tokenSave')}
              </Button>
              {status.secretSet === true && (
                <Button
                  variant="ghost"
                  disabled={busy}
                  onClick={() => {
                    void changeToken(null);
                  }}
                >
                  <Icon icon={Trash2} />
                  {t('alerts.telegram.tokenRemove')}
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
                {t(testing ? 'alerts.channels.testing' : 'alerts.telegram.test')}
              </Button>
            </div>
            <p className="alerts-count">{t('alerts.telegram.testHelp')}</p>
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
